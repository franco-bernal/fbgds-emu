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
    pub c9: Cpu,
    pub c7: Cpu,
    pub cargada: bool,
    pub cuadros: u64,
}

impl Nds {
    pub fn nuevo() -> Nds {
        Nds { sis: Sistema::nuevo(), c9: Cpu::nuevo(true, 0xFFFF_0000), c7: Cpu::nuevo(false, 0), cargada: false, cuadros: 0 }
    }

    pub fn cargar(&mut self, rom: Vec<u8>) -> Result<(), String> {
        *self = Nds::nuevo();
        crate::boot::arrancar(&mut self.sis, &mut self.c9, &mut self.c7, rom)?;
        self.cargada = true;
        Ok(())
    }

    fn ejecutar_cpus(&mut self, n9: u32, n7: u32) {
        for _ in 0..n9 {
            Self::paso(&mut self.sis, &mut self.c9, 0);
        }
        for _ in 0..n7 {
            Self::paso(&mut self.sis, &mut self.c7, 1);
        }
    }

    #[inline]
    fn paso(sis: &mut Sistema, c: &mut Cpu, proc: usize) {
        if c.detenido {
            if sis.ie[proc] & sis.iff[proc] != 0 {
                c.detenido = false;
            } else {
                return;
            }
        }
        if sis.ime[proc] & 1 != 0 && sis.ie[proc] & sis.iff[proc] != 0 && c.cpsr & 0x80 == 0 {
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
        }
        if v == ALTO as u32 {
            self.sis.vblank_flag = true;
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
        self.ejecutar_cpus(INSTR9_LINEA * 256 / 355, INSTR7_LINEA * 256 / 355);
        if (v as usize) < ALTO {
            self.sis.video_linea(v as usize);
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
    pub fn imagen_superior(&self) -> &[u32] {
        self.pantalla(true)
    }
    pub fn imagen_inferior(&self) -> &[u32] {
        self.pantalla(false)
    }
    /// Cuál motor va arriba lo decide POWCNT1 bit 15 (1 = A arriba).
    fn pantalla(&self, arriba: bool) -> &[u32] {
        let a_arriba = self.sis.powcnt1 & 0x8000 != 0;
        if a_arriba == arriba {
            &self.sis.video.a
        } else {
            &self.sis.video.b
        }
    }
    pub const ANCHO: usize = ANCHO;
    pub const ALTO: usize = ALTO;
}
