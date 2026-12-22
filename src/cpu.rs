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

    /// Ejecuta una instrucción. El despacho es por tabla: una sola decisión y cada acción ya sabe sus bits fijos.
    #[inline(always)]
    pub fn ejecutar<B: Bus>(&mut self, b: &mut B) {
        if self.cpsr & 0x20 != 0 {
            let pc = self.r[15].wrapping_sub(4);
            let op = b.codigo16(pc) as u32;
            let acciones = &Tablas::<B>::THUMB;
            acciones[(op >> 8) as usize & 255](self, b, op);
            if !std::mem::take(&mut self.saltado) {
                self.r[15] = self.r[15].wrapping_add(2);
            }
        } else {
            let pc = self.r[15].wrapping_sub(8);
            let op = b.codigo32(pc);
            let cond = op >> 28;
            if cond == 14 || self.condicion(cond) {
                // 0-511: grupo 000 (bits 20-24 y 4-7); 512 en adelante: el resto (bits 20-27)
                let i = if op & 0x0E00_0000 == 0 { (op >> 16 & 0x1F0) | (op >> 4 & 15) } else { 512 + (op >> 20 & 255) };
                let acciones = &Tablas::<B>::ARM;
                acciones[i as usize & 1023](self, b, op);
            } else if cond == 15 && self.v5 {
                self.arm_incondicional(op);
            }
            if !std::mem::take(&mut self.saltado) {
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

    /// Instrucciones ARM poco frecuentes, las que la tabla no resuelve sola: estado, BX, multiplicaciones, intercambio, SWI y ARMv5.
    fn arm_especial<B: Bus>(&mut self, b: &mut B, op: u32) {
        match (op >> 25) & 7 {
            0 => {
                if self.v5 && op & 0x0190_0000 == 0x0100_0000 && self.arm_v5(b, op) {
                    return;
                }
                if op & 0x0FFF_FFF0 == 0x012F_FF10 {
                    self.saltar_cambiando(self.r[(op & 0xF) as usize]); // BX
                } else if op & 0x90 != 0x90 {
                    self.arm_estado(op, false);
                } else if op & 0x60 != 0 {
                    self.arm_media_palabra(b, op);
                } else if op & 0x0FC0_00F0 == 0x0000_0090 {
                    self.arm_multiplicar(op);
                } else if op & 0x0F80_00F0 == 0x0080_0090 {
                    self.arm_multiplicar_largo(op);
                } else if op & 0x0FB0_0FF0 == 0x0100_0090 {
                    self.arm_intercambio(b, op);
                }
            }
            7 if op & 0x0100_0000 != 0 => self.swi(b, ((op >> 16) & 0xFF) as u8),
            7 if self.v5 => {
                self.arm_v5(b, op);
            }
            _ => {}
        }
    }

    #[inline(always)]
    fn arm_datos(&mut self, op: u32, codigo: u32, s: bool, inmediato: bool, por_registro: bool, tipo: u32) {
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

    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn arm_transferencia<B: Bus>(&mut self, b: &mut B, op: u32, registro: bool, pre: bool, sube: bool, byte: bool, escribe_base: bool, carga: bool) {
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
        let mut quedan = lista;
        while quedan != 0 {
            let i = quedan.trailing_zeros() as usize;
            quedan &= quedan - 1;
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
    #[inline(always)]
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

    #[inline(always)]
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

    #[inline(always)]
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

// ---------------------------------------------------------------- tablas de despacho
type Accion<B> = fn(&mut Cpu, &mut B, u32);
struct Tablas<B>(std::marker::PhantomData<B>);

/// Grupo 000: `K` = bits 20-24 en los altos y bits 4-7 en los bajos. Lo poco frecuente va al decodificador completo.
fn arm_grupo0<B: Bus, const K: u32>(c: &mut Cpu, b: &mut B, op: u32) {
    let (g, l) = (K >> 4, K & 15);
    if g & 0x19 == 0x10 || l == 9 {
        c.arm_especial(b, op);
    } else if l & 9 == 9 {
        c.arm_media_palabra(b, op);
    } else {
        c.arm_datos(op, g >> 1, g & 1 != 0, false, l & 1 != 0, l >> 1 & 3);
    }
}

/// Resto de los grupos: `G` = bits 20-27.
fn arm_grupos<B: Bus, const G: u32>(c: &mut Cpu, b: &mut B, op: u32) {
    match G >> 5 {
        1 => c.arm_datos(op, G >> 1 & 15, G & 1 != 0, true, false, 0),
        2 | 3 => {
            if G >> 5 == 3 && op & 0x10 != 0 {
                return; // instrucción no definida
            }
            c.arm_transferencia(b, op, G >> 5 == 3, G & 16 != 0, G & 8 != 0, G & 4 != 0, G & 2 != 0, G & 1 != 0);
        }
        4 => c.arm_bloque(b, op),
        5 => {
            let off = ((op & 0x00FF_FFFF) << 8) as i32 >> 6;
            if G & 16 != 0 {
                c.r[14] = c.r[15].wrapping_sub(4);
            }
            c.saltar(off.wrapping_add(c.r[15] as i32) as u32);
        }
        _ => c.arm_especial(b, op),
    }
}

/// THUMB: `T` = los 8 bits altos, conocidos al compilar.
fn thumb_fijo<B: Bus, const T: u32>(c: &mut Cpu, b: &mut B, op: u32) {
    c.thumb(b, (op & 0xFF) | T << 8);
}

macro_rules! fila {
    ($f:ident, $b:ty, $base:expr) => {
        [
            $f::<$b, { $base }>, $f::<$b, { $base + 1 }>, $f::<$b, { $base + 2 }>, $f::<$b, { $base + 3 }>,
            $f::<$b, { $base + 4 }>, $f::<$b, { $base + 5 }>, $f::<$b, { $base + 6 }>, $f::<$b, { $base + 7 }>,
            $f::<$b, { $base + 8 }>, $f::<$b, { $base + 9 }>, $f::<$b, { $base + 10 }>, $f::<$b, { $base + 11 }>,
            $f::<$b, { $base + 12 }>, $f::<$b, { $base + 13 }>, $f::<$b, { $base + 14 }>, $f::<$b, { $base + 15 }>,
        ]
    };
}
macro_rules! poner {
    ($t:ident, $en:expr, $f:ident, $b:ty, $($h:literal)*) => {
        $({
            let f: [Accion<$b>; 16] = fila!($f, $b, $h * 16);
            let mut i = 0;
            while i < 16 {
                $t[$en + $h * 16 + i] = f[i];
                i += 1;
            }
        })*
    };
}

impl<B: Bus> Tablas<B> {
    const ARM: [Accion<B>; 1024] = {
        let mut t: [Accion<B>; 1024] = [arm_grupos::<B, 0xC0>; 1024];
        poner!(t, 0, arm_grupo0, B, 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31);
        poner!(t, 512, arm_grupos, B, 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
        t
    };
    const THUMB: [Accion<B>; 256] = {
        let mut t: [Accion<B>; 256] = [thumb_fijo::<B, 0>; 256];
        poner!(t, 0, thumb_fijo, B, 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
        t
    };
}
