//! La consola completa: dos procesadores, memorias y un planificador por líneas de pantalla.

use crate::sistema::{Bus7, Bus9, Sistema};
use crate::video::{ALTO, ANCHO};
use crate::Cpu;

pub const LINEAS: u32 = 263;
const INSTR9_LINEA: u32 = 2130;
const INSTR7_LINEA: u32 = 1065;
const CICLOS_BUS_LINEA: u32 = 2130;

pub struct Nds {
    pub sis: Sistema,
    powcnt_cuadro: u16,
    pub c9: Cpu,
    pub c7: Cpu,
    pub cargada: bool,
    pub cuadros: u64,
    pub anillo9: std::collections::VecDeque<(u32, [u32; 16], u32)>,
    pub depurar: bool,
    pub llamadas: Vec<(u32, u32, u32)>,
    pub lr_prev: u32,
    pub pc_prev: u32,
    pub parar_en: Option<u32>,
    pub anillo7: std::collections::VecDeque<u32>,
    pub hist_r5: Vec<(u32, [u32; 16])>,
    pub parada: bool,
}

impl Nds {
    pub fn nuevo() -> Nds {
        Nds { sis: Sistema::nuevo(), powcnt_cuadro: 0x820F, c9: Cpu::nuevo(true, 0xFFFF_0000), c7: Cpu::nuevo(false, 0), cargada: false, cuadros: 0, anillo9: Default::default(), depurar: false, llamadas: Vec::new(), lr_prev: 0, pc_prev: 0, parar_en: None, anillo7: Default::default(), hist_r5: Vec::new(), parada: false }
    }

    pub fn cargar(&mut self, rom: Vec<u8>) -> Result<(), String> {
        *self = Nds::nuevo();
        crate::boot::arrancar(&mut self.sis, &mut self.c9, &mut self.c7, rom)?;
        let codigo: Vec<u8> = self.sis.rom.get(0x0C..0x10).map(|c| c.to_vec()).unwrap_or_default();
        self.sis.guardado = crate::backup::Flash::para_juego(&codigo);
        self.cargada = true;
        Ok(())
    }

    fn ejecutar_cpus(&mut self, n9: u32, n7: u32) {
        if self.depurar {
            self.ejecutar_cpus_depurando(n9, n7);
            return;
        }
        let t0 = crate::Reloj::now();
        Self::correr::<0>(&mut self.sis, &mut self.c9, n9);
        let t1 = crate::Reloj::now();
        Self::correr::<1>(&mut self.sis, &mut self.c7, n7);
        self.sis.perf[0] += (t1 - t0).as_nanos() as u64;
        self.sis.perf[7] += t1.elapsed().as_nanos() as u64;
    }

    /// Camino rápido: ejecuta `n` instrucciones de un procesador.
    /// - Detenido (esperando una interrupción): el resto del turno se omite, porque nada cambia hasta que acabe.
    /// - Espera por pausa: se consume de golpe.
    /// - Bucle de espera: si una vuelta completa deja registros y memoria idénticos, las vueltas que
    ///   quedan de este turno también (los demás agentes solo actúan entre turnos), así que se omiten.
    fn correr<const P: usize>(sis: &mut Sistema, c: &mut Cpu, n: u32) {
        let mut esp: ([u32; 16], u32, u64) = ([0; 16], 0, u64::MAX);
        let mut i = 0;
        while i < n {
            if c.pausa > 0 {
                let k = c.pausa.min(n - i);
                c.pausa -= k;
                i += k;
                continue;
            }
            let pendiente = sis.ie[P] & sis.iff[P] != 0;
            if c.detenido {
                if pendiente {
                    c.detenido = false;
                } else {
                    break;
                }
            }
            if pendiente && sis.ime[P] & 1 != 0 && c.cpsr & 0x80 == 0 {
                if crate::traza("TRAZA_IRQ") {
                    eprintln!("IRQ{} if={:x} ie={:x}", P, sis.iff[P], sis.ie[P]);
                }
                c.excepcion_irq();
            }
            if P == 0 {
                c.ejecutar(&mut Bus9(sis));
            } else {
                c.ejecutar(&mut Bus7(sis));
                if sis.halt7 {
                    sis.halt7 = false;
                    c.detenido = true;
                }
            }
            i += 1;
            if c.atras {
                let s = (c.r, c.cpsr, sis.escr);
                if s == esp {
                    break;
                }
                esp = s;
            }
        }
    }

    fn ejecutar_cpus_depurando(&mut self, n9: u32, n7: u32) {
        for _ in 0..n9 {
            if self.depurar && !self.parada {
                let pc = self.c9.r[15].wrapping_sub(if self.c9.cpsr & 0x20 != 0 { 4 } else { 8 });
                let op = if self.c9.cpsr & 0x20 != 0 { crate::Bus::leer16(&mut Bus9(&mut self.sis), pc) as u32 } else { crate::Bus::leer32(&mut Bus9(&mut self.sis), pc) };
                if self.hist_r5.last().map_or(true, |x| x.1[5] != self.c9.r[5]) {
                    self.hist_r5.push((pc, self.c9.r));
                }
                self.sis.pc_dbg = pc;
                self.anillo9.push_back((pc, self.c9.r, op));
                if self.anillo9.len() > 600 {
                    self.anillo9.pop_front();
                }
                if self.c9.r[14] != self.lr_prev && (self.c9.r[14] & !1) == self.pc_prev.wrapping_add(if self.c9.cpsr & 0x20 != 0 { 2 } else { 4 }) & !1 || (self.c9.r[14] != self.lr_prev && (self.c9.r[14] & !1).wrapping_sub(self.pc_prev) <= 4 && self.c9.r[14] > self.pc_prev) {
                    self.llamadas.push((pc, self.pc_prev, self.cuadros as u32));
                }
                self.lr_prev = self.c9.r[14];
                self.pc_prev = pc;
                if Some(pc) == self.parar_en {
                    self.parada = true;
                }
                if self.sis.parar {
                    self.parada = true;
                }
                let valido = (0x0200_0000..0x0240_0000).contains(&pc) || pc >= 0xFFFF_0000 || (0x027E_0000..0x0280_0000).contains(&pc) || pc < 0x0200_0000;
                if !valido {
                    self.parada = true;
                }
            }
            Self::paso(&mut self.sis, &mut self.c9, 0);
        }
        for _ in 0..n7 {
            if self.depurar && !self.c7.detenido && self.c7.pausa == 0 && self.anillo7.back() != Some(&0x0c) {
                self.anillo7.push_back(self.c7.r[15].wrapping_sub(if self.c7.cpsr & 0x20 != 0 { 4 } else { 8 }));
                if self.anillo7.len() > 20000 { self.anillo7.pop_front(); }
            }
            Self::paso(&mut self.sis, &mut self.c7, 1);
        }
    }

    #[inline]
    fn paso(sis: &mut Sistema, c: &mut Cpu, proc: usize) {
        if c.pausa > 0 {
            c.pausa -= 1;
            return;
        }
        if c.detenido {
            if sis.ie[proc] & sis.iff[proc] != 0 {
                c.detenido = false;
            } else {
                return;
            }
        }
        if sis.ime[proc] & 1 != 0 && sis.ie[proc] & sis.iff[proc] != 0 && c.cpsr & 0x80 == 0 {
            if crate::traza("TRAZA_IRQ") {
                eprintln!("IRQ{} if={:x} ie={:x}", proc, sis.iff[proc], sis.ie[proc]);
            }
            c.excepcion_irq();
        }
        if proc == 0 {
            c.ejecutar(&mut Bus9(sis));
        } else {
            c.ejecutar(&mut Bus7(sis));
            if sis.halt7 {
                sis.halt7 = false;
                c.detenido = true;
            }
        }
    }

    /// Avanza una línea de pantalla.
    fn linea(&mut self) {
        let v = self.sis.vcount as u32;
        // inicio de línea
        self.sis.hblank_flag = false;
        if v == 0 {
            self.sis.vblank_flag = false;
            self.sis.video_inicio_cuadro();
            self.powcnt_cuadro = self.sis.powcnt1;
            self.sis.gx_vblank(); // escena pendiente de cuadros sin dibujo
            if self.sis.io9[0x603] & 0xC0 != 0 {
                self.sis.pedir_irq(0, crate::io::IRQ_GEOMETRIA);
            }
        }
        if v == ALTO as u32 {
            self.sis.vblank_flag = true;
            self.sis.gx_vblank();
            for p in 0..2 {
                if self.sis.dispstat[p] & 8 != 0 {
                    self.sis.pedir_irq(p, crate::io::IRQ_VBLANK);
                }
            }
            self.sis.dma_evento(1, false);
        }
        for p in 0..2 {
            let d = self.sis.dispstat[p];
            let cmp = (d >> 8) | ((d & 0x80) << 1);
            if d & 0x20 != 0 && cmp == v as u16 {
                self.sis.pedir_irq(p, crate::io::IRQ_VCOUNT);
            }
        }
        // primera parte de la línea (zona visible)
        #[cfg(not(target_arch = "wasm32"))]
        let t0 = crate::Reloj::now();
        self.ejecutar_cpus(INSTR9_LINEA * 256 / 355, INSTR7_LINEA * 256 / 355);

        #[cfg(not(target_arch = "wasm32"))]
        let t1 = crate::Reloj::now();
        if (v as usize) < ALTO {
            self.sis.video_linea(v as usize);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.sis.perf[1] += t1.elapsed().as_nanos() as u64;
        }
        // blanqueo horizontal
        self.sis.hblank_flag = true;
        if (v as usize) < ALTO {
            for p in 0..2 {
                if self.sis.dispstat[p] & 0x10 != 0 {
                    self.sis.pedir_irq(p, crate::io::IRQ_HBLANK);
                }
            }
            self.sis.dma_evento(2, true);
        }
        self.ejecutar_cpus(INSTR9_LINEA - INSTR9_LINEA * 256 / 355, INSTR7_LINEA - INSTR7_LINEA * 256 / 355);
        self.sis.avanzar_timers(CICLOS_BUS_LINEA);
        let ta = crate::Reloj::now();
        self.sis.audio_linea();
        self.sis.perf[8] += ta.elapsed().as_nanos() as u64;
        self.sis.vcount = ((v + 1) % LINEAS) as u16;
    }

    /// Un cuadro completo (263 líneas).
    pub fn cuadro(&mut self) {
        if !self.cargada {
            return;
        }
        for _ in 0..LINEAS {
            self.linea();
        }
        self.cuadros += 1;
    }

    pub fn teclas(&mut self, mascara_activa: u16) {
        // bits 0-9: A B Select Start Der Izq Arr Abj R L; 10: X; 11: Y (activas en 1 desde fuera)
        self.sis.teclas = !mascara_activa & 0x03FF;
        self.sis.extkeyin = (self.sis.extkeyin & !0x0003) | (!(mascara_activa >> 10) & 3);
    }
    pub fn toque(&mut self, x: Option<(u16, u16)>) {
        self.sis.tactil = x;
    }
    pub fn a_arriba(&self) -> bool {
        self.powcnt_cuadro & 0x8000 != 0
    }
    pub fn imagen_superior(&self) -> &[u32] {
        self.pantalla(true)
    }
    pub fn imagen_inferior(&self) -> &[u32] {
        self.pantalla(false)
    }
    /// Cuál motor va arriba lo decide POWCNT1 bit 15 (1 = A arriba).
    fn pantalla(&self, arriba: bool) -> &[u32] {
        let a_arriba = self.powcnt_cuadro & 0x8000 != 0;
        if a_arriba == arriba {
            &self.sis.video.a
        } else {
            &self.sis.video.b
        }
    }
    pub const ANCHO: usize = ANCHO;
    pub const ALTO: usize = ALTO;
}
