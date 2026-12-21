//! ARM7TDMI: conjunto ARM de 32 bits y THUMB de 16 bits, modos con registros separados, excepciones.
//! Convención: durante la ejecución `r[15]` vale dirección de la instrucción + 8 (ARM) o + 4 (THUMB), como ve el programa.

use crate::bus::Bus;
use crate::Cpu;

const N: u32 = 1 << 31;
const Z: u32 = 1 << 30;
const C: u32 = 1 << 29;
const V: u32 = 1 << 28;
const Q: u32 = 1 << 27;

pub(crate) fn indice_modo_pub(m: u32) -> usize {
    indice_modo(m)
}

fn indice_modo(m: u32) -> usize {
    match m & 0x1F {
        0x11 => 1,
        0x12 => 2,
        0x13 => 3,
        0x17 => 4,
        0x1B => 5,
        _ => 0,
    }
}

impl Cpu {
    // ------------------------------------------------------------ banderas y modos
    #[inline]
    fn flag(&self, f: u32) -> bool {
        self.cpsr & f != 0
    }
    #[inline]
    fn poner_flag(&mut self, f: u32, v: bool) {
        if v {
            self.cpsr |= f;
        } else {
            self.cpsr &= !f;
        }
    }
    #[inline(always)]
    fn poner_nz(&mut self, r: u32) {
        self.poner_flag(N, r >> 31 != 0);
        self.poner_flag(Z, r == 0);
    }

    #[inline(always)]
    fn condicion(&self, c: u32) -> bool {
        // por condición: máscara de 16 bits indexada por NZCV
        const T: [u16; 16] = {
            let mut t = [0u16; 16];
            let mut c = 0;
            while c < 16 {
                let mut f = 0;
                while f < 16 {
                    let n = f & 8 != 0;
                    let z = f & 4 != 0;
                    let cc = f & 2 != 0;
                    let v = f & 1 != 0;
                    let r = match c {
                        0 => z,
                        1 => !z,
                        2 => cc,
                        3 => !cc,
                        4 => n,
                        5 => !n,
                        6 => v,
                        7 => !v,
                        8 => cc && !z,
                        9 => !cc || z,
                        10 => n == v,
                        11 => n != v,
                        12 => !z && n == v,
                        13 => z || n != v,
                        14 => true,
                        _ => false,
                    };
                    if r { t[c] |= 1 << f; }
                    f += 1;
                }
                c += 1;
            }
            t
        };
        (T[(c & 15) as usize] >> (self.cpsr >> 28)) & 1 != 0
    }

    /// Cambia el modo del procesador guardando y restaurando los registros separados.
    pub(crate) fn cambiar_modo_pub(&mut self, nuevo: u32) {
        self.cambiar_modo(nuevo);
    }

    fn cambiar_modo(&mut self, nuevo: u32) {
        let viejo = self.cpsr & 0x1F;
        let (iv, inu) = (indice_modo(viejo), indice_modo(nuevo));
        if iv == inu {
            return;
        }
        self.sp_banco[iv] = self.r[13];
        self.lr_banco[iv] = self.r[14];
        if iv == 1 {
            for i in 0..5 {
                self.fiq_r[i] = self.r[8 + i];
                self.r[8 + i] = self.usr_r[i];
            }
        }
        if inu == 1 {
            for i in 0..5 {
                self.usr_r[i] = self.r[8 + i];
                self.r[8 + i] = self.fiq_r[i];
            }
        }
        self.r[13] = self.sp_banco[inu];
        self.r[14] = self.lr_banco[inu];
    }

    pub fn escribir_cpsr(&mut self, v: u32) {
        self.cambiar_modo(v & 0x1F);
        self.cpsr = v;
    }

    fn spsr_actual(&self) -> u32 {
        self.spsr[indice_modo(self.cpsr)]
    }

    fn restaurar_cpsr(&mut self) {
        let s = self.spsr_actual();
        self.escribir_cpsr(s);
    }

    fn leer_usuario(&self, i: usize) -> u32 {
        let m = indice_modo(self.cpsr);
        match i {
            13 if m != 0 => self.sp_banco[0],
            14 if m != 0 => self.lr_banco[0],
            8..=12 if m == 1 => self.usr_r[i - 8],
            _ => self.r[i],
        }
    }
    fn escribir_usuario(&mut self, i: usize, v: u32) {
        let m = indice_modo(self.cpsr);
        match i {
            13 if m != 0 => self.sp_banco[0] = v,
            14 if m != 0 => self.lr_banco[0] = v,
            8..=12 if m == 1 => self.usr_r[i - 8] = v,
            _ => self.r[i] = v,
        }
    }

    /// Salto: carga el contador de programa con el destino y vacía la «tubería».
    #[inline(always)]
    pub fn saltar(&mut self, dest: u32) {
        let actual = self.r[15].wrapping_sub(if self.cpsr & 0x20 != 0 { 4 } else { 8 });
        let d = dest & !1;
        self.atras = d < actual && actual - d <= 0x40;
        if self.cpsr & 0x20 != 0 {
            self.r[15] = (dest & !1).wrapping_add(4);
        } else {
            self.r[15] = (dest & !3).wrapping_add(8);
        }
        self.saltado = true;
    }

    pub fn excepcion_irq(&mut self) {
        let siguiente = self.r[15].wrapping_sub(if self.cpsr & 0x20 != 0 { 4 } else { 8 });
        let viejo = self.cpsr;
        self.cambiar_modo(0x12);
        self.cpsr = (viejo & !0x3F) | 0x12 | 0x80;
        self.spsr[2] = viejo;
        self.r[14] = siguiente.wrapping_add(4);
        self.r[15] = self.base_vectores.wrapping_add(0x18).wrapping_add(8);
        self.detenido = false;
    }

    // ------------------------------------------------------------ ejecución
    /// SWI: entra en modo supervisor (vector 0x08). La BIOS de alto nivel se añadirá encima de esto.
    fn swi<B: Bus>(&mut self, b: &mut B, n: u8) {
        if b.swi(self, n) {
            return;
        }
        let siguiente = self.r[15].wrapping_sub(if self.cpsr & 0x20 != 0 { 4 } else { 8 }).wrapping_add(if self.cpsr & 0x20 != 0 { 2 } else { 4 });
        self.entrar_excepcion(0x13, 0x08, siguiente, false);
        self.saltado = true;
    }

    pub fn ejecutar<B: Bus>(&mut self, b: &mut B) {
        self.saltado = false;
        self.atras = false;
        if self.cpsr & 0x20 != 0 {
            let pc = self.r[15].wrapping_sub(4);
            let op = b.leer16(pc) as u32;
            self.thumb(b, op);
            if !self.saltado {
                self.r[15] = self.r[15].wrapping_add(2);
            }
        } else {
            let pc = self.r[15].wrapping_sub(8);
            let op = b.leer32(pc);
            let cond = op >> 28;
            if cond == 15 {
                if self.v5 {
                    self.arm_incondicional(op);
                }
            } else if cond == 14 || self.condicion(cond) {
                self.arm(b, op);
            }
            if !self.saltado {
                self.r[15] = self.r[15].wrapping_add(4);
            }
        }
    }

    #[inline(always)]
    fn desplazar(&self, tipo: u32, v: u32, cant: u32, por_registro: bool) -> (u32, bool) {
        let c = self.flag(C);
        match tipo {
            0 => {
                if cant == 0 {
                    (v, c)
                } else if cant < 32 {
                    (v << cant, (v >> (32 - cant)) & 1 != 0)
                } else if cant == 32 {
                    (0, v & 1 != 0)
                } else {
                    (0, false)
                }
            }
            1 => {
                let cant = if cant == 0 && !por_registro { 32 } else { cant };
                if cant == 0 {
                    (v, c)
                } else if cant < 32 {
                    (v >> cant, (v >> (cant - 1)) & 1 != 0)
                } else if cant == 32 {
                    (0, v >> 31 != 0)
                } else {
                    (0, false)
                }
            }
            2 => {
                let cant = if cant == 0 && !por_registro { 32 } else { cant };
                if cant == 0 {
                    (v, c)
                } else if cant < 32 {
                    (((v as i32) >> cant) as u32, (v >> (cant - 1)) & 1 != 0)
                } else if v >> 31 != 0 {
                    (0xFFFF_FFFF, true)
                } else {
                    (0, false)
                }
            }
            _ => {
                if cant == 0 {
                    if por_registro {
                        (v, c)
                    } else {
                        (((c as u32) << 31) | (v >> 1), v & 1 != 0)
                    }
                } else if cant & 31 == 0 {
                    (v, v >> 31 != 0)
                } else {
                    let k = cant & 31;
                    (v.rotate_right(k), (v >> (k - 1)) & 1 != 0)
                }
            }
        }
    }

    #[inline(always)]
    fn sumar_con(&mut self, a: u32, b: u32, acarreo: u32, flags: bool) -> u32 {
        let r = a as u64 + b as u64 + acarreo as u64;
        let res = r as u32;
        if flags {
            self.poner_nz(res);
            self.poner_flag(C, r > 0xFFFF_FFFF);
            self.poner_flag(V, (!(a ^ b) & (a ^ res)) >> 31 != 0);
        }
        res
    }
    #[inline(always)]
    fn restar_con(&mut self, a: u32, b: u32, acarreo: u32, flags: bool) -> u32 {
        // a - b - (1 - acarreo)  ==  a + !b + acarreo
        let r = a as u64 + (!b) as u64 + acarreo as u64;
        let res = r as u32;
        if flags {
            self.poner_nz(res);
            self.poner_flag(C, r > 0xFFFF_FFFF);
            self.poner_flag(V, ((a ^ b) & (a ^ res)) >> 31 != 0);
        }
        res
    }

    // ------------------------------------------------------------ ARM

    // ------------------------------------------------------------ ARMv5TE (solo ARM9)
    /// Salto que cambia de ARM a THUMB según el bit 0 del destino (en ARMv5 también al cargar el PC).
    fn saltar_cambiando(&mut self, dest: u32) {
        if dest & 1 != 0 {
            self.cpsr |= 0x20;
        } else {
            self.cpsr &= !0x20;
        }
        self.saltar(dest);
    }

    /// Instrucciones con condición 0xF: BLX con desplazamiento y PLD (se ignora).
    fn arm_incondicional(&mut self, op: u32) {
        if (op >> 25) & 7 == 5 {
            let off = ((((op & 0x00FF_FFFF) << 8) as i32) >> 6).wrapping_add(((op >> 24) & 1) as i32 * 2);
            self.r[14] = self.r[15].wrapping_sub(4);
            let destino = (self.r[15] as i32).wrapping_add(off) as u32;
            self.cpsr |= 0x20;
            self.saltar(destino | 1);
        }
    }

    fn suma_saturada(&mut self, a: i32, b: i32) -> u32 {
        match a.checked_add(b) {
            Some(v) => v as u32,
            None => {
                self.cpsr |= Q;
                if a < 0 { i32::MIN as u32 } else { i32::MAX as u32 }
            }
        }
    }
    fn resta_saturada(&mut self, a: i32, b: i32) -> u32 {
        match a.checked_sub(b) {
            Some(v) => v as u32,
            None => {
                self.cpsr |= Q;
                if a < 0 { i32::MIN as u32 } else { i32::MAX as u32 }
            }
        }
    }

    /// Devuelve `true` si la instrucción era de ARMv5 y ya se ejecutó.
    fn arm_v5<B: Bus>(&mut self, b: &mut B, op: u32) -> bool {
        let rd = ((op >> 12) & 0xF) as usize;
        let rm = (op & 0xF) as usize;
        // CLZ
        if op & 0x0FFF_0FF0 == 0x016F_0F10 {
            self.r[((op >> 12) & 0xF) as usize] = self.r[rm].leading_zeros();
            return true;
        }
        // BLX con registro
        if op & 0x0FFF_FFF0 == 0x012F_FF30 {
            let d = self.r[rm];
            self.r[14] = self.r[15].wrapping_sub(4);
            self.saltar_cambiando(d);
            return true;
        }
        // QADD, QSUB, QDADD, QDSUB
        if op & 0x0F90_0FF0 == 0x0100_0050 {
            let rn = ((op >> 16) & 0xF) as usize;
            let (vm, vn) = (self.r[rm] as i32, self.r[rn] as i32);
            let res = match (op >> 21) & 3 {
                0 => self.suma_saturada(vm, vn),
                1 => self.resta_saturada(vm, vn),
                2 => {
                    let doble = self.suma_saturada(vn, vn) as i32;
                    self.suma_saturada(vm, doble)
                }
                _ => {
                    let doble = self.suma_saturada(vn, vn) as i32;
                    self.resta_saturada(vm, doble)
                }
            };
            self.r[rd] = res;
            return true;
        }
        // Multiplicaciones de 16 bits: SMLAxy, SMLAWy/SMULWy, SMLALxy, SMULxy
        if op & 0x0F90_0090 == 0x0100_0080 {
            let rdh = ((op >> 16) & 0xF) as usize;
            let rn = ((op >> 12) & 0xF) as usize;
            let rs = ((op >> 8) & 0xF) as usize;
            let x = op & 0x20 != 0;
            let y = op & 0x40 != 0;
            let mitad = |v: u32, alta: bool| -> i32 { (if alta { v >> 16 } else { v }) as u16 as i16 as i32 };
            match (op >> 21) & 3 {
                0 => {
                    // SMLAxy
                    let p = mitad(self.r[rm], x).wrapping_mul(mitad(self.r[rs], y));
                    let acc = self.r[rn] as i32;
                    let (res, ovf) = p.overflowing_add(acc);
                    if ovf {
                        self.cpsr |= Q;
                    }
                    self.r[rdh] = res as u32;
                }
                1 => {
                    // SMLAWy (x = 0) o SMULWy (x = 1)
                    let p = ((self.r[rm] as i32 as i64) * (mitad(self.r[rs], y) as i64)) >> 16;
                    if x {
                        self.r[rdh] = p as u32;
                    } else {
                        let acc = self.r[rn] as i32;
                        let (res, ovf) = (p as i32).overflowing_add(acc);
                        if ovf {
                            self.cpsr |= Q;
                        }
                        self.r[rdh] = res as u32;
                    }
                }
                2 => {
                    // SMLALxy: acumula en RdHi:RdLo
                    let p = (mitad(self.r[rm], x) as i64) * (mitad(self.r[rs], y) as i64);
                    let acc = ((self.r[rdh] as u64) << 32 | self.r[rn] as u64) as i64;
                    let res = acc.wrapping_add(p) as u64;
                    self.r[rn] = res as u32;
                    self.r[rdh] = (res >> 32) as u32;
                }
                _ => {
                    // SMULxy
                    let p = mitad(self.r[rm], x).wrapping_mul(mitad(self.r[rs], y));
                    self.r[rdh] = p as u32;
                }
            }
            return true;
        }
        // Transferencia con el coprocesador 15 (MRC / MCR)
        if op & 0x0F00_0F10 == 0x0E00_0F10 {
            let cn = (op >> 16) & 0xF;
            let cm = op & 0xF;
            let op2 = (op >> 5) & 7;
            if op & 0x0010_0000 != 0 {
                let v = b.cp15_leer(cn, cm, op2);
                if rd == 15 {
                    self.cpsr = (self.cpsr & 0x0FFF_FFFF) | (v & 0xF000_0000);
                } else {
                    self.r[rd] = v;
                }
            } else {
                let v = if rd == 15 { self.r[15] } else { self.r[rd] };
                if cn == 7 && cm == 0 && op2 == 4 {
                    self.detenido = true; // esperar interrupción
                }
                b.cp15_escribir(cn, cm, op2, v);
            }
            return true;
        }
        false
    }

    fn arm<B: Bus>(&mut self, b: &mut B, op: u32) {
        match (op >> 25) & 7 {
            0 => {
                if self.v5 && op & 0x0190_0000 == 0x0100_0000 && self.arm_v5(b, op) {
                    return;
                }
                if op & 0x0FFF_FFF0 == 0x012F_FF10 {
                    // BX
                    let d = self.r[(op & 0xF) as usize];
                    if d & 1 != 0 {
                        self.cpsr |= 0x20;
                    } else {
                        self.cpsr &= !0x20;
                    }
                    self.saltar(d);
                } else if op & 0x90 == 0x90 {
                    if op & 0x60 == 0 {
                        if op & 0x0FC0_00F0 == 0x0000_0090 {
                            self.arm_multiplicar(op);
                        } else if op & 0x0F80_00F0 == 0x0080_0090 {
                            self.arm_multiplicar_largo(op);
                        } else if op & 0x0FB0_0FF0 == 0x0100_0090 {
                            self.arm_intercambio(b, op);
                        }
                    } else {
                        self.arm_media_palabra(b, op);
                    }
                } else {
                    self.arm_datos(op, false);
                }
            }
            1 => self.arm_datos(op, true),
            2 | 3 => {
                if op & 0x0200_0010 == 0x0200_0010 {
                    return; // instrucción no definida
                }
                self.arm_transferencia(b, op);
            }
            4 => self.arm_bloque(b, op),
            5 => {
                let mut off = ((op & 0x00FF_FFFF) << 8) as i32 >> 6;
                if op & 0x0100_0000 != 0 {
                    self.r[14] = self.r[15].wrapping_sub(4);
                }
                off = off.wrapping_add(self.r[15] as i32);
                self.saltar(off as u32);
            }
            7 if op & 0x0100_0000 != 0 => self.swi(b, ((op >> 16) & 0xFF) as u8),
            7 => {
                if self.v5 {
                    self.arm_v5(b, op);
                }
            }
            _ => {}
        }
    }

    fn arm_datos(&mut self, op: u32, inmediato: bool) {
        let modo = if inmediato { 0 } else { 1 + ((op >> 5) & 3) + ((op >> 4) & 1) * 4 };
        match ((op >> 20) & 0x1F) | modo << 5 {
            0 => self.arm_datos_g(op, 0, false, true, false, 0),
            1 => self.arm_datos_g(op, 0, true, true, false, 0),
            2 => self.arm_datos_g(op, 1, false, true, false, 0),
            3 => self.arm_datos_g(op, 1, true, true, false, 0),
            4 => self.arm_datos_g(op, 2, false, true, false, 0),
            5 => self.arm_datos_g(op, 2, true, true, false, 0),
            6 => self.arm_datos_g(op, 3, false, true, false, 0),
            7 => self.arm_datos_g(op, 3, true, true, false, 0),
            8 => self.arm_datos_g(op, 4, false, true, false, 0),
            9 => self.arm_datos_g(op, 4, true, true, false, 0),
            10 => self.arm_datos_g(op, 5, false, true, false, 0),
            11 => self.arm_datos_g(op, 5, true, true, false, 0),
            12 => self.arm_datos_g(op, 6, false, true, false, 0),
            13 => self.arm_datos_g(op, 6, true, true, false, 0),
            14 => self.arm_datos_g(op, 7, false, true, false, 0),
            15 => self.arm_datos_g(op, 7, true, true, false, 0),
            16 => self.arm_datos_g(op, 8, false, true, false, 0),
            17 => self.arm_datos_g(op, 8, true, true, false, 0),
            18 => self.arm_datos_g(op, 9, false, true, false, 0),
            19 => self.arm_datos_g(op, 9, true, true, false, 0),
            20 => self.arm_datos_g(op, 10, false, true, false, 0),
            21 => self.arm_datos_g(op, 10, true, true, false, 0),
            22 => self.arm_datos_g(op, 11, false, true, false, 0),
            23 => self.arm_datos_g(op, 11, true, true, false, 0),
            24 => self.arm_datos_g(op, 12, false, true, false, 0),
            25 => self.arm_datos_g(op, 12, true, true, false, 0),
            26 => self.arm_datos_g(op, 13, false, true, false, 0),
            27 => self.arm_datos_g(op, 13, true, true, false, 0),
            28 => self.arm_datos_g(op, 14, false, true, false, 0),
            29 => self.arm_datos_g(op, 14, true, true, false, 0),
            30 => self.arm_datos_g(op, 15, false, true, false, 0),
            31 => self.arm_datos_g(op, 15, true, true, false, 0),
            32 => self.arm_datos_g(op, 0, false, false, false, 0),
            33 => self.arm_datos_g(op, 0, true, false, false, 0),
            34 => self.arm_datos_g(op, 1, false, false, false, 0),
            35 => self.arm_datos_g(op, 1, true, false, false, 0),
            36 => self.arm_datos_g(op, 2, false, false, false, 0),
            37 => self.arm_datos_g(op, 2, true, false, false, 0),
            38 => self.arm_datos_g(op, 3, false, false, false, 0),
            39 => self.arm_datos_g(op, 3, true, false, false, 0),
            40 => self.arm_datos_g(op, 4, false, false, false, 0),
            41 => self.arm_datos_g(op, 4, true, false, false, 0),
            42 => self.arm_datos_g(op, 5, false, false, false, 0),
            43 => self.arm_datos_g(op, 5, true, false, false, 0),
            44 => self.arm_datos_g(op, 6, false, false, false, 0),
            45 => self.arm_datos_g(op, 6, true, false, false, 0),
            46 => self.arm_datos_g(op, 7, false, false, false, 0),
            47 => self.arm_datos_g(op, 7, true, false, false, 0),
            48 => self.arm_datos_g(op, 8, false, false, false, 0),
            49 => self.arm_datos_g(op, 8, true, false, false, 0),
            50 => self.arm_datos_g(op, 9, false, false, false, 0),
            51 => self.arm_datos_g(op, 9, true, false, false, 0),
            52 => self.arm_datos_g(op, 10, false, false, false, 0),
            53 => self.arm_datos_g(op, 10, true, false, false, 0),
            54 => self.arm_datos_g(op, 11, false, false, false, 0),
            55 => self.arm_datos_g(op, 11, true, false, false, 0),
            56 => self.arm_datos_g(op, 12, false, false, false, 0),
            57 => self.arm_datos_g(op, 12, true, false, false, 0),
            58 => self.arm_datos_g(op, 13, false, false, false, 0),
            59 => self.arm_datos_g(op, 13, true, false, false, 0),
            60 => self.arm_datos_g(op, 14, false, false, false, 0),
            61 => self.arm_datos_g(op, 14, true, false, false, 0),
            62 => self.arm_datos_g(op, 15, false, false, false, 0),
            63 => self.arm_datos_g(op, 15, true, false, false, 0),
            64 => self.arm_datos_g(op, 0, false, false, false, 1),
            65 => self.arm_datos_g(op, 0, true, false, false, 1),
            66 => self.arm_datos_g(op, 1, false, false, false, 1),
            67 => self.arm_datos_g(op, 1, true, false, false, 1),
            68 => self.arm_datos_g(op, 2, false, false, false, 1),
            69 => self.arm_datos_g(op, 2, true, false, false, 1),
            70 => self.arm_datos_g(op, 3, false, false, false, 1),
            71 => self.arm_datos_g(op, 3, true, false, false, 1),
            72 => self.arm_datos_g(op, 4, false, false, false, 1),
            73 => self.arm_datos_g(op, 4, true, false, false, 1),
            74 => self.arm_datos_g(op, 5, false, false, false, 1),
            75 => self.arm_datos_g(op, 5, true, false, false, 1),
            76 => self.arm_datos_g(op, 6, false, false, false, 1),
            77 => self.arm_datos_g(op, 6, true, false, false, 1),
            78 => self.arm_datos_g(op, 7, false, false, false, 1),
            79 => self.arm_datos_g(op, 7, true, false, false, 1),
            80 => self.arm_datos_g(op, 8, false, false, false, 1),
            81 => self.arm_datos_g(op, 8, true, false, false, 1),
            82 => self.arm_datos_g(op, 9, false, false, false, 1),
            83 => self.arm_datos_g(op, 9, true, false, false, 1),
            84 => self.arm_datos_g(op, 10, false, false, false, 1),
            85 => self.arm_datos_g(op, 10, true, false, false, 1),
            86 => self.arm_datos_g(op, 11, false, false, false, 1),
            87 => self.arm_datos_g(op, 11, true, false, false, 1),
            88 => self.arm_datos_g(op, 12, false, false, false, 1),
            89 => self.arm_datos_g(op, 12, true, false, false, 1),
            90 => self.arm_datos_g(op, 13, false, false, false, 1),
            91 => self.arm_datos_g(op, 13, true, false, false, 1),
            92 => self.arm_datos_g(op, 14, false, false, false, 1),
            93 => self.arm_datos_g(op, 14, true, false, false, 1),
            94 => self.arm_datos_g(op, 15, false, false, false, 1),
            95 => self.arm_datos_g(op, 15, true, false, false, 1),
            96 => self.arm_datos_g(op, 0, false, false, false, 2),
            97 => self.arm_datos_g(op, 0, true, false, false, 2),
            98 => self.arm_datos_g(op, 1, false, false, false, 2),
            99 => self.arm_datos_g(op, 1, true, false, false, 2),
            100 => self.arm_datos_g(op, 2, false, false, false, 2),
            101 => self.arm_datos_g(op, 2, true, false, false, 2),
            102 => self.arm_datos_g(op, 3, false, false, false, 2),
            103 => self.arm_datos_g(op, 3, true, false, false, 2),
            104 => self.arm_datos_g(op, 4, false, false, false, 2),
            105 => self.arm_datos_g(op, 4, true, false, false, 2),
            106 => self.arm_datos_g(op, 5, false, false, false, 2),
            107 => self.arm_datos_g(op, 5, true, false, false, 2),
            108 => self.arm_datos_g(op, 6, false, false, false, 2),
            109 => self.arm_datos_g(op, 6, true, false, false, 2),
            110 => self.arm_datos_g(op, 7, false, false, false, 2),
            111 => self.arm_datos_g(op, 7, true, false, false, 2),
            112 => self.arm_datos_g(op, 8, false, false, false, 2),
            113 => self.arm_datos_g(op, 8, true, false, false, 2),
            114 => self.arm_datos_g(op, 9, false, false, false, 2),
            115 => self.arm_datos_g(op, 9, true, false, false, 2),
            116 => self.arm_datos_g(op, 10, false, false, false, 2),
            117 => self.arm_datos_g(op, 10, true, false, false, 2),
            118 => self.arm_datos_g(op, 11, false, false, false, 2),
            119 => self.arm_datos_g(op, 11, true, false, false, 2),
            120 => self.arm_datos_g(op, 12, false, false, false, 2),
            121 => self.arm_datos_g(op, 12, true, false, false, 2),
            122 => self.arm_datos_g(op, 13, false, false, false, 2),
            123 => self.arm_datos_g(op, 13, true, false, false, 2),
            124 => self.arm_datos_g(op, 14, false, false, false, 2),
            125 => self.arm_datos_g(op, 14, true, false, false, 2),
            126 => self.arm_datos_g(op, 15, false, false, false, 2),
            127 => self.arm_datos_g(op, 15, true, false, false, 2),
            128 => self.arm_datos_g(op, 0, false, false, false, 3),
            129 => self.arm_datos_g(op, 0, true, false, false, 3),
            130 => self.arm_datos_g(op, 1, false, false, false, 3),
            131 => self.arm_datos_g(op, 1, true, false, false, 3),
            132 => self.arm_datos_g(op, 2, false, false, false, 3),
            133 => self.arm_datos_g(op, 2, true, false, false, 3),
            134 => self.arm_datos_g(op, 3, false, false, false, 3),
            135 => self.arm_datos_g(op, 3, true, false, false, 3),
            136 => self.arm_datos_g(op, 4, false, false, false, 3),
            137 => self.arm_datos_g(op, 4, true, false, false, 3),
            138 => self.arm_datos_g(op, 5, false, false, false, 3),
            139 => self.arm_datos_g(op, 5, true, false, false, 3),
            140 => self.arm_datos_g(op, 6, false, false, false, 3),
            141 => self.arm_datos_g(op, 6, true, false, false, 3),
            142 => self.arm_datos_g(op, 7, false, false, false, 3),
            143 => self.arm_datos_g(op, 7, true, false, false, 3),
            144 => self.arm_datos_g(op, 8, false, false, false, 3),
            145 => self.arm_datos_g(op, 8, true, false, false, 3),
            146 => self.arm_datos_g(op, 9, false, false, false, 3),
            147 => self.arm_datos_g(op, 9, true, false, false, 3),
            148 => self.arm_datos_g(op, 10, false, false, false, 3),
            149 => self.arm_datos_g(op, 10, true, false, false, 3),
            150 => self.arm_datos_g(op, 11, false, false, false, 3),
            151 => self.arm_datos_g(op, 11, true, false, false, 3),
            152 => self.arm_datos_g(op, 12, false, false, false, 3),
            153 => self.arm_datos_g(op, 12, true, false, false, 3),
            154 => self.arm_datos_g(op, 13, false, false, false, 3),
            155 => self.arm_datos_g(op, 13, true, false, false, 3),
            156 => self.arm_datos_g(op, 14, false, false, false, 3),
            157 => self.arm_datos_g(op, 14, true, false, false, 3),
            158 => self.arm_datos_g(op, 15, false, false, false, 3),
            159 => self.arm_datos_g(op, 15, true, false, false, 3),
            160 => self.arm_datos_g(op, 0, false, false, true, 0),
            161 => self.arm_datos_g(op, 0, true, false, true, 0),
            162 => self.arm_datos_g(op, 1, false, false, true, 0),
            163 => self.arm_datos_g(op, 1, true, false, true, 0),
            164 => self.arm_datos_g(op, 2, false, false, true, 0),
            165 => self.arm_datos_g(op, 2, true, false, true, 0),
            166 => self.arm_datos_g(op, 3, false, false, true, 0),
            167 => self.arm_datos_g(op, 3, true, false, true, 0),
            168 => self.arm_datos_g(op, 4, false, false, true, 0),
            169 => self.arm_datos_g(op, 4, true, false, true, 0),
            170 => self.arm_datos_g(op, 5, false, false, true, 0),
            171 => self.arm_datos_g(op, 5, true, false, true, 0),
            172 => self.arm_datos_g(op, 6, false, false, true, 0),
            173 => self.arm_datos_g(op, 6, true, false, true, 0),
            174 => self.arm_datos_g(op, 7, false, false, true, 0),
            175 => self.arm_datos_g(op, 7, true, false, true, 0),
            176 => self.arm_datos_g(op, 8, false, false, true, 0),
            177 => self.arm_datos_g(op, 8, true, false, true, 0),
            178 => self.arm_datos_g(op, 9, false, false, true, 0),
            179 => self.arm_datos_g(op, 9, true, false, true, 0),
            180 => self.arm_datos_g(op, 10, false, false, true, 0),
            181 => self.arm_datos_g(op, 10, true, false, true, 0),
            182 => self.arm_datos_g(op, 11, false, false, true, 0),
            183 => self.arm_datos_g(op, 11, true, false, true, 0),
            184 => self.arm_datos_g(op, 12, false, false, true, 0),
            185 => self.arm_datos_g(op, 12, true, false, true, 0),
            186 => self.arm_datos_g(op, 13, false, false, true, 0),
            187 => self.arm_datos_g(op, 13, true, false, true, 0),
            188 => self.arm_datos_g(op, 14, false, false, true, 0),
            189 => self.arm_datos_g(op, 14, true, false, true, 0),
            190 => self.arm_datos_g(op, 15, false, false, true, 0),
            191 => self.arm_datos_g(op, 15, true, false, true, 0),
            192 => self.arm_datos_g(op, 0, false, false, true, 1),
            193 => self.arm_datos_g(op, 0, true, false, true, 1),
            194 => self.arm_datos_g(op, 1, false, false, true, 1),
            195 => self.arm_datos_g(op, 1, true, false, true, 1),
            196 => self.arm_datos_g(op, 2, false, false, true, 1),
            197 => self.arm_datos_g(op, 2, true, false, true, 1),
            198 => self.arm_datos_g(op, 3, false, false, true, 1),
            199 => self.arm_datos_g(op, 3, true, false, true, 1),
            200 => self.arm_datos_g(op, 4, false, false, true, 1),
            201 => self.arm_datos_g(op, 4, true, false, true, 1),
            202 => self.arm_datos_g(op, 5, false, false, true, 1),
            203 => self.arm_datos_g(op, 5, true, false, true, 1),
            204 => self.arm_datos_g(op, 6, false, false, true, 1),
            205 => self.arm_datos_g(op, 6, true, false, true, 1),
            206 => self.arm_datos_g(op, 7, false, false, true, 1),
            207 => self.arm_datos_g(op, 7, true, false, true, 1),
            208 => self.arm_datos_g(op, 8, false, false, true, 1),
            209 => self.arm_datos_g(op, 8, true, false, true, 1),
            210 => self.arm_datos_g(op, 9, false, false, true, 1),
            211 => self.arm_datos_g(op, 9, true, false, true, 1),
            212 => self.arm_datos_g(op, 10, false, false, true, 1),
            213 => self.arm_datos_g(op, 10, true, false, true, 1),
            214 => self.arm_datos_g(op, 11, false, false, true, 1),
            215 => self.arm_datos_g(op, 11, true, false, true, 1),
            216 => self.arm_datos_g(op, 12, false, false, true, 1),
            217 => self.arm_datos_g(op, 12, true, false, true, 1),
            218 => self.arm_datos_g(op, 13, false, false, true, 1),
            219 => self.arm_datos_g(op, 13, true, false, true, 1),
            220 => self.arm_datos_g(op, 14, false, false, true, 1),
            221 => self.arm_datos_g(op, 14, true, false, true, 1),
            222 => self.arm_datos_g(op, 15, false, false, true, 1),
            223 => self.arm_datos_g(op, 15, true, false, true, 1),
            224 => self.arm_datos_g(op, 0, false, false, true, 2),
            225 => self.arm_datos_g(op, 0, true, false, true, 2),
            226 => self.arm_datos_g(op, 1, false, false, true, 2),
            227 => self.arm_datos_g(op, 1, true, false, true, 2),
            228 => self.arm_datos_g(op, 2, false, false, true, 2),
            229 => self.arm_datos_g(op, 2, true, false, true, 2),
            230 => self.arm_datos_g(op, 3, false, false, true, 2),
            231 => self.arm_datos_g(op, 3, true, false, true, 2),
            232 => self.arm_datos_g(op, 4, false, false, true, 2),
            233 => self.arm_datos_g(op, 4, true, false, true, 2),
            234 => self.arm_datos_g(op, 5, false, false, true, 2),
            235 => self.arm_datos_g(op, 5, true, false, true, 2),
            236 => self.arm_datos_g(op, 6, false, false, true, 2),
            237 => self.arm_datos_g(op, 6, true, false, true, 2),
            238 => self.arm_datos_g(op, 7, false, false, true, 2),
            239 => self.arm_datos_g(op, 7, true, false, true, 2),
            240 => self.arm_datos_g(op, 8, false, false, true, 2),
            241 => self.arm_datos_g(op, 8, true, false, true, 2),
            242 => self.arm_datos_g(op, 9, false, false, true, 2),
            243 => self.arm_datos_g(op, 9, true, false, true, 2),
            244 => self.arm_datos_g(op, 10, false, false, true, 2),
            245 => self.arm_datos_g(op, 10, true, false, true, 2),
            246 => self.arm_datos_g(op, 11, false, false, true, 2),
            247 => self.arm_datos_g(op, 11, true, false, true, 2),
            248 => self.arm_datos_g(op, 12, false, false, true, 2),
            249 => self.arm_datos_g(op, 12, true, false, true, 2),
            250 => self.arm_datos_g(op, 13, false, false, true, 2),
            251 => self.arm_datos_g(op, 13, true, false, true, 2),
            252 => self.arm_datos_g(op, 14, false, false, true, 2),
            253 => self.arm_datos_g(op, 14, true, false, true, 2),
            254 => self.arm_datos_g(op, 15, false, false, true, 2),
            255 => self.arm_datos_g(op, 15, true, false, true, 2),
            256 => self.arm_datos_g(op, 0, false, false, true, 3),
            257 => self.arm_datos_g(op, 0, true, false, true, 3),
            258 => self.arm_datos_g(op, 1, false, false, true, 3),
            259 => self.arm_datos_g(op, 1, true, false, true, 3),
            260 => self.arm_datos_g(op, 2, false, false, true, 3),
            261 => self.arm_datos_g(op, 2, true, false, true, 3),
            262 => self.arm_datos_g(op, 3, false, false, true, 3),
            263 => self.arm_datos_g(op, 3, true, false, true, 3),
            264 => self.arm_datos_g(op, 4, false, false, true, 3),
            265 => self.arm_datos_g(op, 4, true, false, true, 3),
            266 => self.arm_datos_g(op, 5, false, false, true, 3),
            267 => self.arm_datos_g(op, 5, true, false, true, 3),
            268 => self.arm_datos_g(op, 6, false, false, true, 3),
            269 => self.arm_datos_g(op, 6, true, false, true, 3),
            270 => self.arm_datos_g(op, 7, false, false, true, 3),
            271 => self.arm_datos_g(op, 7, true, false, true, 3),
            272 => self.arm_datos_g(op, 8, false, false, true, 3),
            273 => self.arm_datos_g(op, 8, true, false, true, 3),
            274 => self.arm_datos_g(op, 9, false, false, true, 3),
            275 => self.arm_datos_g(op, 9, true, false, true, 3),
            276 => self.arm_datos_g(op, 10, false, false, true, 3),
            277 => self.arm_datos_g(op, 10, true, false, true, 3),
            278 => self.arm_datos_g(op, 11, false, false, true, 3),
            279 => self.arm_datos_g(op, 11, true, false, true, 3),
            280 => self.arm_datos_g(op, 12, false, false, true, 3),
            281 => self.arm_datos_g(op, 12, true, false, true, 3),
            282 => self.arm_datos_g(op, 13, false, false, true, 3),
            283 => self.arm_datos_g(op, 13, true, false, true, 3),
            284 => self.arm_datos_g(op, 14, false, false, true, 3),
            285 => self.arm_datos_g(op, 14, true, false, true, 3),
            286 => self.arm_datos_g(op, 15, false, false, true, 3),
            287 => self.arm_datos_g(op, 15, true, false, true, 3),
            _ => unsafe { std::hint::unreachable_unchecked() },
        }
    }

    #[inline(always)]
    fn arm_datos_g(&mut self, op: u32, codigo: u32, s: bool, inmediato: bool, por_registro: bool, tipo: u32) {
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;

        // Transferencias de registros de estado (MRS/MSR) viven en el espacio de TST..CMN sin bit S.
        if !s && (8..=11).contains(&codigo) {
            self.arm_estado(op, inmediato);
            return;
        }

        let extra = if por_registro { 4 } else { 0 };
        let (op2, carry) = if inmediato {
            let rot = ((op >> 8) & 0xF) * 2;
            let v = (op & 0xFF).rotate_right(rot);
            (v, if rot == 0 { self.flag(C) } else { v >> 31 != 0 })
        } else {
            let rm = (op & 0xF) as usize;
            let mut vm = self.r[rm];
            if rm == 15 {
                vm = vm.wrapping_add(extra);
            }
            let cant = if por_registro { self.r[((op >> 8) & 0xF) as usize] & 0xFF } else { (op >> 7) & 0x1F };
            if por_registro {
                self.ciclos_paso += 1;
            }
            self.desplazar(tipo, vm, cant, por_registro)
        };
        let mut a = self.r[rn];
        if rn == 15 {
            a = a.wrapping_add(extra);
        }
        let cin = self.flag(C) as u32;
        let flags = s;
        let res = match codigo {
            0 | 8 => a & op2,
            1 | 9 => a ^ op2,
            2 | 10 => self.restar_con(a, op2, 1, flags),
            3 => self.restar_con(op2, a, 1, flags),
            4 | 11 => self.sumar_con(a, op2, 0, flags),
            5 => self.sumar_con(a, op2, cin, flags),
            6 => self.restar_con(a, op2, cin, flags),
            7 => self.restar_con(op2, a, cin, flags),
            12 => a | op2,
            13 => op2,
            14 => a & !op2,
            _ => !op2,
        };
        let logica = matches!(codigo, 0 | 1 | 8 | 9 | 12 | 13 | 14 | 15);
        if s && rd == 15 {
            // Con Rd = R15 y S, el procesador copia SPSR a CPSR (también en las comparaciones mal codificadas).
            self.restaurar_cpsr();
        } else if s && logica {
            self.poner_nz(res);
            self.poner_flag(C, carry);
        }
        if !(8..=11).contains(&codigo) {
            if rd == 15 {
                self.saltar(res);
            } else {
                self.r[rd] = res;
            }
        }
    }

    fn arm_estado(&mut self, op: u32, inmediato: bool) {
        let usa_spsr = op & 0x0040_0000 != 0;
        if (op >> 21) & 1 == 0 {
            // MRS
            let rd = ((op >> 12) & 0xF) as usize;
            self.r[rd] = if usa_spsr { self.spsr_actual() } else { self.cpsr };
            return;
        }
        // MSR
        let valor = if inmediato { (op & 0xFF).rotate_right(((op >> 8) & 0xF) * 2) } else { self.r[(op & 0xF) as usize] };
        let mut mascara = 0u32;
        if op & 0x0001_0000 != 0 {
            mascara |= 0x0000_00FF;
        }
        if op & 0x0002_0000 != 0 {
            mascara |= 0x0000_FF00;
        }
        if op & 0x0004_0000 != 0 {
            mascara |= 0x00FF_0000;
        }
        if op & 0x0008_0000 != 0 {
            mascara |= 0xFF00_0000;
        }
        if usa_spsr {
            let i = indice_modo(self.cpsr);
            if i != 0 {
                self.spsr[i] = (self.spsr[i] & !mascara) | (valor & mascara);
            }
        } else {
            if self.cpsr & 0x1F == 0x10 {
                mascara &= 0xFF00_0000; // en modo usuario solo las banderas
            }
            let nuevo = (self.cpsr & !mascara) | (valor & mascara);
            self.escribir_cpsr(nuevo);
        }
    }

    fn arm_multiplicar(&mut self, op: u32) {
        let rd = ((op >> 16) & 0xF) as usize;
        let rn = ((op >> 12) & 0xF) as usize;
        let rs = ((op >> 8) & 0xF) as usize;
        let rm = (op & 0xF) as usize;
        let mut r = self.r[rm].wrapping_mul(self.r[rs]);
        if op & 0x0020_0000 != 0 {
            r = r.wrapping_add(self.r[rn]);
        }
        self.r[rd] = r;
        if op & 0x0010_0000 != 0 {
            self.poner_nz(r);
        }
        self.ciclos_paso += 3;
    }

    fn arm_multiplicar_largo(&mut self, op: u32) {
        let rdhi = ((op >> 16) & 0xF) as usize;
        let rdlo = ((op >> 12) & 0xF) as usize;
        let rs = ((op >> 8) & 0xF) as usize;
        let rm = (op & 0xF) as usize;
        let con_signo = op & 0x0040_0000 != 0;
        let acumular = op & 0x0020_0000 != 0;
        let mut r: u64 = if con_signo {
            ((self.r[rm] as i32 as i64) * (self.r[rs] as i32 as i64)) as u64
        } else {
            (self.r[rm] as u64) * (self.r[rs] as u64)
        };
        if acumular {
            r = r.wrapping_add(((self.r[rdhi] as u64) << 32) | self.r[rdlo] as u64);
        }
        self.r[rdlo] = r as u32;
        self.r[rdhi] = (r >> 32) as u32;
        if op & 0x0010_0000 != 0 {
            self.poner_flag(N, r >> 63 != 0);
            self.poner_flag(Z, r == 0);
        }
        self.ciclos_paso += 4;
    }

    fn arm_intercambio<B: Bus>(&mut self, b: &mut B, op: u32) {
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let rm = (op & 0xF) as usize;
        let dir = self.r[rn];
        if op & 0x0040_0000 != 0 {
            let v = b.leer8(dir);
            let nuevo = self.r[rm] as u8;
            b.escribir8(dir, nuevo);
            self.r[rd] = v as u32;
        } else {
            let v = b.leer32(dir).rotate_right((dir & 3) * 8);
            let nuevo = self.r[rm];
            b.escribir32(dir, nuevo);
            self.r[rd] = v;
        }
    }

    fn arm_media_palabra<B: Bus>(&mut self, b: &mut B, op: u32) {
        let pre = op & 0x0100_0000 != 0;
        let sube = op & 0x0080_0000 != 0;
        let inmediato = op & 0x0040_0000 != 0;
        let escribe_base = op & 0x0020_0000 != 0;
        let carga = op & 0x0010_0000 != 0;
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let sh = (op >> 5) & 3;
        let desp = if inmediato { ((op >> 4) & 0xF0) | (op & 0xF) } else { self.r[(op & 0xF) as usize] };
        let base = self.r[rn];
        let con_desp = if sube { base.wrapping_add(desp) } else { base.wrapping_sub(desp) };
        let dir = if pre { con_desp } else { base };
        if !carga && sh >= 2 {
            // ARMv5TE: LDRD (sh = 2) y STRD (sh = 3) con el par Rd, Rd+1
            if !self.v5 || rd >= 14 {
                return;
            }
            if sh == 2 {
                let (a, c) = (b.leer32(dir), b.leer32(dir.wrapping_add(4)));
                self.r[rd] = a;
                self.r[rd + 1] = c;
            } else {
                let (a, c) = (self.r[rd], self.r[rd + 1]);
                b.escribir32(dir, a);
                b.escribir32(dir.wrapping_add(4), c);
            }
            if !pre || escribe_base {
                self.r[rn] = con_desp;
            }
            return;
        }
        if carga {
            let v = match sh {
                1 => (b.leer16(dir) as u32).rotate_right((dir & 1) * 8),
                2 => b.leer8(dir) as i8 as i32 as u32,
                _ => {
                    if dir & 1 != 0 {
                        b.leer8(dir) as i8 as i32 as u32
                    } else {
                        b.leer16(dir) as i16 as i32 as u32
                    }
                }
            };
            if (!pre || escribe_base) && rn != rd {
                self.r[rn] = con_desp;
            }
            if rd == 15 {
                self.saltar(v);
            } else {
                self.r[rd] = v;
            }
        } else {
            let mut v = self.r[rd];
            if rd == 15 {
                v = v.wrapping_add(4);
            }
            b.escribir16(dir, v as u16);
            if !pre || escribe_base {
                self.r[rn] = con_desp;
            }
        }
    }

    fn arm_transferencia<B: Bus>(&mut self, b: &mut B, op: u32) {
        match (op >> 20) & 0x3F {
            0 => self.arm_transferencia_g(b, op, false, false, false, false, false, false),
            1 => self.arm_transferencia_g(b, op, false, false, false, false, false, true),
            2 => self.arm_transferencia_g(b, op, false, false, false, false, true, false),
            3 => self.arm_transferencia_g(b, op, false, false, false, false, true, true),
            4 => self.arm_transferencia_g(b, op, false, false, false, true, false, false),
            5 => self.arm_transferencia_g(b, op, false, false, false, true, false, true),
            6 => self.arm_transferencia_g(b, op, false, false, false, true, true, false),
            7 => self.arm_transferencia_g(b, op, false, false, false, true, true, true),
            8 => self.arm_transferencia_g(b, op, false, false, true, false, false, false),
            9 => self.arm_transferencia_g(b, op, false, false, true, false, false, true),
            10 => self.arm_transferencia_g(b, op, false, false, true, false, true, false),
            11 => self.arm_transferencia_g(b, op, false, false, true, false, true, true),
            12 => self.arm_transferencia_g(b, op, false, false, true, true, false, false),
            13 => self.arm_transferencia_g(b, op, false, false, true, true, false, true),
            14 => self.arm_transferencia_g(b, op, false, false, true, true, true, false),
            15 => self.arm_transferencia_g(b, op, false, false, true, true, true, true),
            16 => self.arm_transferencia_g(b, op, false, true, false, false, false, false),
            17 => self.arm_transferencia_g(b, op, false, true, false, false, false, true),
            18 => self.arm_transferencia_g(b, op, false, true, false, false, true, false),
            19 => self.arm_transferencia_g(b, op, false, true, false, false, true, true),
            20 => self.arm_transferencia_g(b, op, false, true, false, true, false, false),
            21 => self.arm_transferencia_g(b, op, false, true, false, true, false, true),
            22 => self.arm_transferencia_g(b, op, false, true, false, true, true, false),
            23 => self.arm_transferencia_g(b, op, false, true, false, true, true, true),
            24 => self.arm_transferencia_g(b, op, false, true, true, false, false, false),
            25 => self.arm_transferencia_g(b, op, false, true, true, false, false, true),
            26 => self.arm_transferencia_g(b, op, false, true, true, false, true, false),
            27 => self.arm_transferencia_g(b, op, false, true, true, false, true, true),
            28 => self.arm_transferencia_g(b, op, false, true, true, true, false, false),
            29 => self.arm_transferencia_g(b, op, false, true, true, true, false, true),
            30 => self.arm_transferencia_g(b, op, false, true, true, true, true, false),
            31 => self.arm_transferencia_g(b, op, false, true, true, true, true, true),
            32 => self.arm_transferencia_g(b, op, true, false, false, false, false, false),
            33 => self.arm_transferencia_g(b, op, true, false, false, false, false, true),
            34 => self.arm_transferencia_g(b, op, true, false, false, false, true, false),
            35 => self.arm_transferencia_g(b, op, true, false, false, false, true, true),
            36 => self.arm_transferencia_g(b, op, true, false, false, true, false, false),
            37 => self.arm_transferencia_g(b, op, true, false, false, true, false, true),
            38 => self.arm_transferencia_g(b, op, true, false, false, true, true, false),
            39 => self.arm_transferencia_g(b, op, true, false, false, true, true, true),
            40 => self.arm_transferencia_g(b, op, true, false, true, false, false, false),
            41 => self.arm_transferencia_g(b, op, true, false, true, false, false, true),
            42 => self.arm_transferencia_g(b, op, true, false, true, false, true, false),
            43 => self.arm_transferencia_g(b, op, true, false, true, false, true, true),
            44 => self.arm_transferencia_g(b, op, true, false, true, true, false, false),
            45 => self.arm_transferencia_g(b, op, true, false, true, true, false, true),
            46 => self.arm_transferencia_g(b, op, true, false, true, true, true, false),
            47 => self.arm_transferencia_g(b, op, true, false, true, true, true, true),
            48 => self.arm_transferencia_g(b, op, true, true, false, false, false, false),
            49 => self.arm_transferencia_g(b, op, true, true, false, false, false, true),
            50 => self.arm_transferencia_g(b, op, true, true, false, false, true, false),
            51 => self.arm_transferencia_g(b, op, true, true, false, false, true, true),
            52 => self.arm_transferencia_g(b, op, true, true, false, true, false, false),
            53 => self.arm_transferencia_g(b, op, true, true, false, true, false, true),
            54 => self.arm_transferencia_g(b, op, true, true, false, true, true, false),
            55 => self.arm_transferencia_g(b, op, true, true, false, true, true, true),
            56 => self.arm_transferencia_g(b, op, true, true, true, false, false, false),
            57 => self.arm_transferencia_g(b, op, true, true, true, false, false, true),
            58 => self.arm_transferencia_g(b, op, true, true, true, false, true, false),
            59 => self.arm_transferencia_g(b, op, true, true, true, false, true, true),
            60 => self.arm_transferencia_g(b, op, true, true, true, true, false, false),
            61 => self.arm_transferencia_g(b, op, true, true, true, true, false, true),
            62 => self.arm_transferencia_g(b, op, true, true, true, true, true, false),
            63 => self.arm_transferencia_g(b, op, true, true, true, true, true, true),
            _ => unsafe { std::hint::unreachable_unchecked() },
        }
    }

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn arm_transferencia_g<B: Bus>(&mut self, b: &mut B, op: u32, registro: bool, pre: bool, sube: bool, byte: bool, escribe_base: bool, carga: bool) {
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let desp = if registro {
            let rm = self.r[(op & 0xF) as usize];
            self.desplazar((op >> 5) & 3, rm, (op >> 7) & 0x1F, false).0
        } else {
            op & 0xFFF
        };
        let base = self.r[rn];
        let con_desp = if sube { base.wrapping_add(desp) } else { base.wrapping_sub(desp) };
        let dir = if pre { con_desp } else { base };
        if carga {
            let v = if byte { b.leer8(dir) as u32 } else { b.leer32(dir).rotate_right((dir & 3) * 8) };
            if (!pre || escribe_base) && rn != rd {
                self.r[rn] = con_desp;
            }
            if rd == 15 {
                if self.v5 {
                    self.saltar_cambiando(v);
                } else {
                    self.saltar(v);
                }
            } else {
                self.r[rd] = v;
            }
            self.ciclos_paso += 1;
        } else {
            let mut v = self.r[rd];
            if rd == 15 {
                v = v.wrapping_add(4);
            }
            if byte {
                b.escribir8(dir, v as u8);
            } else {
                b.escribir32(dir, v);
            }
            if !pre || escribe_base {
                self.r[rn] = con_desp;
            }
        }
    }

    fn arm_bloque<B: Bus>(&mut self, b: &mut B, op: u32) {
        let pre = op & 0x0100_0000 != 0;
        let sube = op & 0x0080_0000 != 0;
        let con_s = op & 0x0040_0000 != 0;
        let escribe_base = op & 0x0020_0000 != 0;
        let carga = op & 0x0010_0000 != 0;
        let rn = ((op >> 16) & 0xF) as usize;
        let mut lista = op & 0xFFFF;
        let vacia = lista == 0;
        if vacia {
            lista = 0x8000;
        }
        let n = if vacia { 16 } else { lista.count_ones() };
        let base = self.r[rn];
        let (inicio, final_) = match (sube, pre) {
            (true, false) => (base, base.wrapping_add(4 * n)),
            (true, true) => (base.wrapping_add(4), base.wrapping_add(4 * n)),
            (false, false) => (base.wrapping_sub(4 * n).wrapping_add(4), base.wrapping_sub(4 * n)),
            (false, true) => (base.wrapping_sub(4 * n), base.wrapping_sub(4 * n)),
        };
        let final_ = if vacia && !sube { base.wrapping_sub(0x40) } else if vacia { base.wrapping_add(0x40) } else { final_ };
        let usuario = con_s && !(carga && lista & 0x8000 != 0);
        let primero = lista.trailing_zeros() as usize;
        if escribe_base && !carga && lista & (1 << rn) != 0 && primero != rn {
            self.r[rn] = final_;
        }
        let mut dir = inicio;
        for i in 0..16usize {
            if lista & (1 << i) == 0 {
                continue;
            }
            if carga {
                let v = b.leer32(dir);
                if i == 15 {
                    if con_s {
                        self.restaurar_cpsr();
                        self.saltar(v);
                    } else if self.v5 {
                        self.saltar_cambiando(v);
                    } else {
                        self.saltar(v);
                    }
                } else if usuario {
                    self.escribir_usuario(i, v);
                } else {
                    self.r[i] = v;
                }
            } else {
                let mut v = if usuario { self.leer_usuario(i) } else { self.r[i] };
                if i == 15 {
                    v = v.wrapping_add(4);
                }
                b.escribir32(dir, v);
            }
            dir = dir.wrapping_add(4);
        }
        if escribe_base && !(carga && lista & (1 << rn) != 0) {
            self.r[rn] = final_;
        }
    }

    // ------------------------------------------------------------ THUMB
    fn alu_thumb(&mut self, codigo: u32, rd: usize, rs: usize) {
        let a = self.r[rd];
        let b = self.r[rs];
        let cin = self.flag(C) as u32;
        let res;
        match codigo {
            0 => {
                res = a & b;
                self.poner_nz(res);
            }
            1 => {
                res = a ^ b;
                self.poner_nz(res);
            }
            2 | 3 | 4 | 7 => {
                let tipo = match codigo {
                    2 => 0,
                    3 => 1,
                    4 => 2,
                    _ => 3,
                };
                let (v, c) = self.desplazar(tipo, a, b & 0xFF, true);
                res = v;
                self.poner_nz(res);
                self.poner_flag(C, c);
                self.ciclos_paso += 1;
            }
            5 => res = self.sumar_con(a, b, cin, true),
            6 => res = self.restar_con(a, b, cin, true),
            8 => {
                self.poner_nz(a & b);
                return;
            }
            9 => res = self.restar_con(0, b, 1, true),
            10 => {
                self.restar_con(a, b, 1, true);
                return;
            }
            11 => {
                self.sumar_con(a, b, 0, true);
                return;
            }
            12 => {
                res = a | b;
                self.poner_nz(res);
            }
            13 => {
                res = a.wrapping_mul(b);
                self.poner_nz(res);
                self.ciclos_paso += 3;
            }
            14 => {
                res = a & !b;
                self.poner_nz(res);
            }
            _ => {
                res = !b;
                self.poner_nz(res);
            }
        }
        self.r[rd] = res;
    }

    fn thumb<B: Bus>(&mut self, b: &mut B, op: u32) {
        match op >> 13 {
            0 => {
                let rd = (op & 7) as usize;
                let rs = ((op >> 3) & 7) as usize;
                if (op >> 11) & 3 == 3 {
                    let inmediato = op & 0x0400 != 0;
                    let valor = if inmediato { (op >> 6) & 7 } else { self.r[((op >> 6) & 7) as usize] };
                    let a = self.r[rs];
                    self.r[rd] = if op & 0x0200 != 0 { self.restar_con(a, valor, 1, true) } else { self.sumar_con(a, valor, 0, true) };
                } else {
                    let tipo = (op >> 11) & 3;
                    let cant = (op >> 6) & 0x1F;
                    let (v, c) = self.desplazar(tipo, self.r[rs], cant, false);
                    self.r[rd] = v;
                    self.poner_nz(v);
                    self.poner_flag(C, c);
                }
            }
            1 => {
                let rd = ((op >> 8) & 7) as usize;
                let imm = op & 0xFF;
                let a = self.r[rd];
                match (op >> 11) & 3 {
                    0 => {
                        self.r[rd] = imm;
                        self.poner_nz(imm);
                    }
                    1 => {
                        self.restar_con(a, imm, 1, true);
                    }
                    2 => self.r[rd] = self.sumar_con(a, imm, 0, true),
                    _ => self.r[rd] = self.restar_con(a, imm, 1, true),
                }
            }
            2 => self.thumb_010(b, op),
            3 => {
                // 011: carga/almacenamiento con desplazamiento inmediato
                let rd = (op & 7) as usize;
                let rb = ((op >> 3) & 7) as usize;
                let off = (op >> 6) & 0x1F;
                let byte = op & 0x1000 != 0;
                let carga = op & 0x0800 != 0;
                if byte {
                    let dir = self.r[rb].wrapping_add(off);
                    if carga {
                        self.r[rd] = b.leer8(dir) as u32;
                    } else {
                        b.escribir8(dir, self.r[rd] as u8);
                    }
                } else {
                    let dir = self.r[rb].wrapping_add(off << 2);
                    if carga {
                        self.r[rd] = b.leer32(dir).rotate_right((dir & 3) * 8);
                    } else {
                        b.escribir32(dir, self.r[rd]);
                    }
                }
            }
            4 => {
                if op & 0x1000 == 0 {
                    // 1000: media palabra con desplazamiento
                    let rd = (op & 7) as usize;
                    let rb = ((op >> 3) & 7) as usize;
                    let dir = self.r[rb].wrapping_add(((op >> 6) & 0x1F) << 1);
                    if op & 0x0800 != 0 {
                        self.r[rd] = (b.leer16(dir) as u32).rotate_right((dir & 1) * 8);
                    } else {
                        b.escribir16(dir, self.r[rd] as u16);
                    }
                } else {
                    // 1001: relativo a SP
                    let rd = ((op >> 8) & 7) as usize;
                    let dir = self.r[13].wrapping_add((op & 0xFF) << 2);
                    if op & 0x0800 != 0 {
                        self.r[rd] = b.leer32(dir).rotate_right((dir & 3) * 8);
                    } else {
                        b.escribir32(dir, self.r[rd]);
                    }
                }
            }
            5 => {
                if op & 0x1000 == 0 {
                    // 1010: cargar dirección
                    let rd = ((op >> 8) & 7) as usize;
                    let imm = (op & 0xFF) << 2;
                    self.r[rd] = if op & 0x0800 != 0 { self.r[13].wrapping_add(imm) } else { (self.r[15] & !3).wrapping_add(imm) };
                } else if op & 0x0F00 == 0 {
                    // 10110000: sumar a SP
                    let imm = (op & 0x7F) << 2;
                    self.r[13] = if op & 0x80 != 0 { self.r[13].wrapping_sub(imm) } else { self.r[13].wrapping_add(imm) };
                } else if op & 0x0600 == 0x0400 {
                    self.thumb_push_pop(b, op);
                }
            }
            6 => {
                if op & 0x1000 == 0 {
                    self.thumb_bloque(b, op);
                } else {
                    let cond = (op >> 8) & 0xF;
                    if cond == 0xF {
                        self.swi(b, (op & 0xFF) as u8);
                    } else if cond != 0xE && self.condicion(cond) {
                        let off = ((op & 0xFF) as u8 as i8 as i32) << 1;
                        self.saltar((self.r[15] as i32).wrapping_add(off) as u32);
                    }
                }
            }
            _ => match (op >> 11) & 3 {
                0 => {
                    let off = (((op & 0x7FF) << 21) as i32) >> 20;
                    self.saltar((self.r[15] as i32).wrapping_add(off) as u32);
                }
                1 if self.v5 => {
                    // BLX con desplazamiento: segunda mitad; pasa a ARM
                    let destino = self.r[14].wrapping_add((op & 0x7FF) << 1) & !3;
                    self.r[14] = self.r[15].wrapping_sub(2) | 1;
                    self.cpsr &= !0x20;
                    self.saltar(destino);
                }
                2 => {
                    let off = (((op & 0x7FF) << 21) as i32) >> 9;
                    self.r[14] = (self.r[15] as i32).wrapping_add(off) as u32;
                }
                3 => {
                    let destino = self.r[14].wrapping_add((op & 0x7FF) << 1);
                    self.r[14] = self.r[15].wrapping_sub(2) | 1;
                    self.saltar(destino);
                }
                _ => {}
            },
        }
    }

    fn thumb_010<B: Bus>(&mut self, b: &mut B, op: u32) {
        if op & 0x1000 == 0 {
            if op & 0x0C00 == 0 {
                // 010000: ALU
                self.alu_thumb((op >> 6) & 0xF, (op & 7) as usize, ((op >> 3) & 7) as usize);
            } else if op & 0x0C00 == 0x0400 {
                // 010001: registros altos y BX
                let rd = ((op & 7) | ((op >> 4) & 8)) as usize;
                let rs = ((op >> 3) & 0xF) as usize;
                let vs = self.r[rs];
                match (op >> 8) & 3 {
                    0 => {
                        let v = self.r[rd].wrapping_add(vs);
                        if rd == 15 {
                            self.saltar(v);
                        } else {
                            self.r[rd] = v;
                        }
                    }
                    1 => {
                        let a = self.r[rd];
                        self.restar_con(a, vs, 1, true);
                    }
                    2 => {
                        if rd == 15 {
                            self.saltar(vs);
                        } else {
                            self.r[rd] = vs;
                        }
                    }
                    _ => {
                        if self.v5 && op & 0x80 != 0 {
                            self.r[14] = self.r[15].wrapping_sub(2) | 1; // BLX
                        }
                        if vs & 1 == 0 {
                            self.cpsr &= !0x20;
                        }
                        self.saltar(vs);
                    }
                }
            } else {
                // 01001: carga relativa al PC
                let rd = ((op >> 8) & 7) as usize;
                let dir = (self.r[15] & !3).wrapping_add((op & 0xFF) << 2);
                self.r[rd] = b.leer32(dir);
            }
        } else {
            // 0101: carga/almacenamiento con registro
            let rd = (op & 7) as usize;
            let dir = self.r[((op >> 3) & 7) as usize].wrapping_add(self.r[((op >> 6) & 7) as usize]);
            match (op >> 9) & 7 {
                0 => b.escribir32(dir, self.r[rd]),
                1 => b.escribir16(dir, self.r[rd] as u16),
                2 => b.escribir8(dir, self.r[rd] as u8),
                3 => self.r[rd] = b.leer8(dir) as i8 as i32 as u32,
                4 => self.r[rd] = b.leer32(dir).rotate_right((dir & 3) * 8),
                5 => self.r[rd] = (b.leer16(dir) as u32).rotate_right((dir & 1) * 8),
                6 => self.r[rd] = b.leer8(dir) as u32,
                _ => {
                    self.r[rd] = if dir & 1 != 0 { b.leer8(dir) as i8 as i32 as u32 } else { b.leer16(dir) as i16 as i32 as u32 };
                }
            }
        }
    }

    fn thumb_push_pop<B: Bus>(&mut self, b: &mut B, op: u32) {
        let lista = op & 0xFF;
        let extra = op & 0x100 != 0;
        if op & 0x0800 == 0 {
            // PUSH
            let n = lista.count_ones() + extra as u32;
            let mut dir = self.r[13].wrapping_sub(4 * n);
            self.r[13] = dir;
            for i in 0..8 {
                if lista & (1 << i) != 0 {
                    b.escribir32(dir, self.r[i]);
                    dir = dir.wrapping_add(4);
                }
            }
            if extra {
                b.escribir32(dir, self.r[14]);
            }
        } else {
            // POP
            let mut dir = self.r[13];
            for i in 0..8 {
                if lista & (1 << i) != 0 {
                    self.r[i] = b.leer32(dir);
                    dir = dir.wrapping_add(4);
                }
            }
            if extra {
                let v = b.leer32(dir);
                dir = dir.wrapping_add(4);
                self.r[13] = dir;
                if self.v5 {
                    self.saltar_cambiando(v);
                } else {
                    self.saltar(v);
                }
            } else {
                self.r[13] = dir;
            }
        }
    }

    fn thumb_bloque<B: Bus>(&mut self, b: &mut B, op: u32) {
        let rb = ((op >> 8) & 7) as usize;
        let mut lista = op & 0xFF;
        let carga = op & 0x0800 != 0;
        let vacia = lista == 0;
        let base = self.r[rb];
        let n = if vacia { 16 } else { lista.count_ones() };
        let final_ = base.wrapping_add(if vacia { 0x40 } else { 4 * n });
        if vacia {
            // Caso raro: lista vacía transfiere R15 y suma 0x40.
            if carga {
                let v = b.leer32(base);
                self.r[rb] = final_;
                self.saltar(v);
            } else {
                b.escribir32(base, self.r[15].wrapping_add(2));
                self.r[rb] = final_;
            }
            return;
        }
        let primero = lista.trailing_zeros() as usize;
        let mut dir = base;
        if !carga && lista & (1 << rb) != 0 && primero != rb {
            self.r[rb] = final_;
        }
        for i in 0..8usize {
            if lista & (1 << i) == 0 {
                continue;
            }
            if carga {
                self.r[i] = b.leer32(dir);
            } else {
                b.escribir32(dir, self.r[i]);
            }
            dir = dir.wrapping_add(4);
        }
        lista &= 0xFF;
        if !(carga && lista & (1 << rb) != 0) {
            self.r[rb] = final_;
        }
    }
}
