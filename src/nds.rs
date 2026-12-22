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
    /// POWCNT1 al empezar el cuadro: decide qué motor gráfico va en cada pantalla
    powcnt_cuadro: u16,
    pub cargada: bool,
}

impl Nds {
    pub fn nuevo() -> Nds {
        Nds { sis: Sistema::nuevo(), c9: Cpu::nuevo(true, 0xFFFF_0000), c7: Cpu::nuevo(false, 0), powcnt_cuadro: 0x820F, cargada: false }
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
        let t0 = crate::Reloj::now();
        Self::correr::<0>(&mut self.sis, &mut self.c9, n9);
        self.sis.perf[0] += t0.elapsed().as_nanos() as u64;
        let t1 = crate::Reloj::now();
        Self::correr::<1>(&mut self.sis, &mut self.c7, n7);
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
            // casi nunca hay nada pendiente: una sola comprobación para los tres casos
            if (c.pausa != 0) | c.detenido | (sis.ie[P] & sis.iff[P] != 0) {
                if c.pausa > 0 {
                    let k = c.pausa.min(n - i);
                    c.pausa -= k;
                    i += k;
                    continue;
                }
                if sis.ie[P] & sis.iff[P] == 0 {
                    break; // detenido y sin interrupción que lo despierte
                }
                c.detenido = false;
                if sis.ime[P] & 1 != 0 && c.cpsr & 0x80 == 0 {
                    c.excepcion_irq();
                }
            }
            Self::instruccion::<P>(sis, c);
            if P == 1 && sis.halt7 {
                sis.halt7 = false;
                c.detenido = true;
            }
            i += 1;
            if std::mem::take(&mut c.atras) {
                let s = (c.r, c.cpsr, sis.escr);
                if s == esp {
                    break;
                }
                esp = s;
            }
        }
    }

    #[inline(always)]
    fn instruccion<const P: usize>(sis: &mut Sistema, c: &mut Cpu) {
        if P == 0 {
            c.ejecutar(&mut Bus9(sis));
        } else {
            c.ejecutar(&mut Bus7(sis));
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
        self.ejecutar_cpus(INSTR9_LINEA * 256 / 355, INSTR7_LINEA * 256 / 355);

        let t1 = crate::Reloj::now();
        if (v as usize) < ALTO {
            self.sis.video_linea(v as usize);
        }
        self.sis.perf[1] += t1.elapsed().as_nanos() as u64;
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
