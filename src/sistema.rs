//! Estado compartido de la consola: memorias, registros de E/S, interrupciones, FIFO entre procesadores,
//! temporizadores y DMA. Cada procesador lo ve a través de su propio bus (`Bus9` y `Bus7`).

use crate::Bus;
use std::collections::VecDeque;

pub fn leer_io16(io: &[u8], off: usize) -> u16 {
    io[off] as u16 | (io[off + 1] as u16) << 8
}

pub const RAM: usize = 4 << 20;
pub const VRAM_TOTAL: usize = 0xA4000;

#[derive(Clone, Copy, Default)]
pub struct Temporizador {
    pub contador: u16,
    pub recarga: u16,
    pub control: u16,
    /// Resto de ciclos (en ciclos de bus) que aún no completan una cuenta.
    pub resto: u32,
}

#[derive(Clone, Copy, Default)]
pub struct Dma {
    pub origen: u32,
    pub destino: u32,
    pub cuenta: u32,
    pub control: u16,
    pub origen_int: u32,
    pub destino_int: u32,
    pub cuenta_int: u32,
}

/// Páginas de 16 KB de las tablas de acceso rápido (cubren los primeros 64 MB del mapa).
pub const PAGINAS: usize = 0x1000;

pub struct Sistema {
    pub ram: Vec<u8>,
    pub wram: Vec<u8>,
    pub wram7: Vec<u8>,
    pub itcm: Vec<u8>,
    pub dtcm: Vec<u8>,
    pub vram: Vec<u8>,
    pub pal: Vec<u8>,
    pub oam: Vec<u8>,
    pub bios9: Vec<u8>,
    pub bios7: Vec<u8>,
    pub rom: Vec<u8>,
    pub io9: Vec<u8>,
    pub io7: Vec<u8>,
    pub audio: crate::audio::Audio,
    // CP15 (solo ARM9)
    pub cp15_control: u32,
    pub dtcm_base: u32,
    pub dtcm_activa: bool,
    pub itcm_activa: bool,
    pub itcm_tam: u32,
    pub dtcm_reg: u32,
    pub itcm_reg: u32,
    // memorias configurables
    pub wramcnt: u8,
    pub vramcnt: [u8; 9],
    /// Para cada región de VRAM y cada página de 16 KB: desplazamiento dentro de `vram` o `u32::MAX` si no está mapeada.
    pub pag_bg_a: [u32; 32],
    pub pag_obj_a: [u32; 16],
    pub pag_bg_b: [u32; 8],
    pub pag_obj_b: [u32; 8],
    /// Paletas extendidas: por motor, 4 ranuras de 8 KB para fondos y 1 bloque de 8 KB para objetos (desplazamiento en `vram`).
    pub ext_bg: [[u32; 4]; 2],
    pub ext_obj: [u32; 2],
    pub gx: crate::gx::Gx,
    pub perf: [u64; 16],
    /// Cuenta de escrituras de las CPU y lecturas con efecto (FIFO, cartucho): sirve para detectar bucles de espera.
    pub escr: u64,
    pub pal_sucia: bool,
    /// Si es verdadero no se dibujan ni el 2D ni el 3D (solo se emula).
    pub sin_dibujo: bool,
    /// imagen del motor A en alta definición (solo con el 3D a escala > 1)
    pub hd_a: Vec<u32>,
    pub hd_b: Vec<u32>,
    pub tex_slot: [u32; 4],
    pub tex_pal: [u32; 8],
    /// sube cuando cambia qué bancos hay en las texturas: mientras están ahí el procesador no puede escribirlos
    pub tex_version: u32,
    pub pag_arm7: [u32; 16],
    // interrupciones
    pub ime: [u32; 2],
    pub ie: [u32; 2],
    pub iff: [u32; 2],
    // pantalla
    pub vcount: u16,
    pub dispstat: [u16; 2],
    pub teclas: u16,
    pub extkeyin: u16,
    pub tactil: Option<(u16, u16)>,
    // IPC
    pub ipc_sync: [u16; 2],
    pub fifo: [VecDeque<u32>; 2],
    pub fifo_cnt: [u16; 2],
    pub fifo_ultimo: [u32; 2],
    // temporizadores y DMA
    pub timers: [[Temporizador; 4]; 2],
    pub dma: [[Dma; 4]; 2],
    // cartucho
    pub rom_cnt: u32,
    pub cart_cmd: [u8; 8],
    pub cart_buf: VecDeque<u32>,
    pub cart_dir: u32,
    pub cart_resto: u32,
    // división y raíz cuadrada (solo ARM9)
    pub div_cnt: u16,
    pub div_num: u64,
    pub div_den: u64,
    pub div_res: u64,
    pub div_rem: u64,
    pub sqrt_cnt: u16,
    pub sqrt_param: u64,
    pub sqrt_res: u32,
    // otros
    pub powcnt1: u16,
    pub ciclos_bus: u64,
    pub hblank_flag: bool,
    pub halt7: bool,
    pub cart_log: Vec<u32>,
    pub cart_cuenta: u32,
    pub guardado: crate::backup::Flash,
    pub aux_dato: u8,
    pub flash: Vec<u8>,
    pub flash_wel: bool,
    pub spi_cmd: u8,
    pub rtc: crate::rtc::Rtc,
    pub vblank_flag: bool,
    pub spi_estado: u8,
    pub spi_cuenta: u8,
    pub spi_dir: u32,
    pub spi_salida: u8,
    pub spi_valor: u16,
    pub video: crate::video::Video,
    /// Tablas de páginas de 4 KB (0x00000000..0x03FFFFFF): puntero al inicio de la página o 0.
    pub pag9: Vec<usize>,
    /// igual, para escribir: las páginas con código traducido quedan en 0 y pasan por `escribir_codigo`
    pub pag9e: Vec<usize>,
    pub pag7l: Vec<usize>,
    pub pag7e: Vec<usize>,
    /// página de código en uso de cada procesador: (número de página, dirección en memoria)
    codigo: [(u32, usize); 2],
    pub jit: crate::jit::Jit,
}

impl Sistema {
    pub fn nuevo() -> Sistema {
        Sistema {
            ram: vec![0; RAM],
            wram: vec![0; 0x8000],
            wram7: vec![0; 0x10000],
            itcm: vec![0; 0x8000],
            dtcm: vec![0; 0x4000],
            vram: vec![0; VRAM_TOTAL],
            pal: vec![0; 0x800],
            oam: vec![0; 0x800],
            bios9: vec![0; 0x8000],
            bios7: vec![0; 0x4000],
            rom: Vec::new(),
            io9: vec![0; 0x2000],
            io7: vec![0; 0x2000],
            audio: Default::default(),
            cp15_control: 0x0000_0078,
            dtcm_base: 0x027C_0000,
            dtcm_activa: false,
            itcm_activa: false,
            itcm_tam: 0,
            dtcm_reg: 0,
            itcm_reg: 0,
            wramcnt: 3,
            vramcnt: [0; 9],
            pag_bg_a: [u32::MAX; 32],
            pag_obj_a: [u32::MAX; 16],
            pag_bg_b: [u32::MAX; 8],
            pag_obj_b: [u32::MAX; 8],
            ext_bg: [[u32::MAX; 4]; 2],
            ext_obj: [u32::MAX; 2],
            gx: crate::gx::Gx::nuevo(),
            perf: [0; 16],
            escr: 0,
            pal_sucia: true,
            sin_dibujo: false,
            hd_a: Vec::new(),
            hd_b: Vec::new(),
            tex_slot: [u32::MAX; 4],
            tex_pal: [u32::MAX; 8],
            tex_version: 0,
            pag_arm7: [u32::MAX; 16],
            ime: [0; 2],
            ie: [0; 2],
            iff: [0; 2],
            vcount: 0,
            dispstat: [0; 2],
            teclas: 0x03FF,
            extkeyin: 0x007F,
            tactil: None,
            ipc_sync: [0; 2],
            fifo: [VecDeque::new(), VecDeque::new()],
            fifo_cnt: [0x0101; 2],
            fifo_ultimo: [0; 2],
            timers: [[Temporizador::default(); 4]; 2],
            dma: [[Dma::default(); 4]; 2],
            rom_cnt: 0,
            cart_cmd: [0; 8],
            cart_buf: VecDeque::new(),
            cart_dir: 0,
            cart_resto: 0,
            div_cnt: 0,
            div_num: 0,
            div_den: 0,
            div_res: 0,
            div_rem: 0,
            sqrt_cnt: 0,
            sqrt_param: 0,
            sqrt_res: 0,
            powcnt1: 0x820F,
            ciclos_bus: 0,
            hblank_flag: false,
            halt7: false,
            cart_log: Vec::new(),
            cart_cuenta: 0,
            guardado: crate::backup::Flash::nuevo(),
            aux_dato: 0,
            flash: Vec::new(),
            flash_wel: false,
            spi_cmd: 0,
            rtc: Default::default(),
            vblank_flag: false,
            spi_estado: 0,
            spi_cuenta: 0,
            spi_dir: 0,
            spi_salida: 0,
            spi_valor: 0,
            video: crate::video::Video::nuevo(),
            pag9: vec![0; PAGINAS],
            pag9e: vec![0; PAGINAS],
            pag7l: vec![0; PAGINAS],
            pag7e: vec![0; PAGINAS],
            codigo: [(u32::MAX, 0); 2],
            jit: crate::jit::Jit::nuevo(),
        }
    }

    /// Recalcula las tablas de páginas de memoria plana (tras cambiar CP15 o WRAMCNT).
    /// Una página vale solo si sus 16 KB son contiguos en la misma memoria; si no, queda en 0 y va por el camino lento.
    pub fn remapear_mem(&mut self) {
        self.codigo = [(u32::MAX, 0); 2];
        fn pagina(donde: impl Fn(u32) -> usize, a: u32) -> usize {
            let m = donde(a);
            if m != 0 && (1..4).all(|k| donde(a + k * 0x1000) == m + k as usize * 0x1000) { m } else { 0 }
        }
        let dir = |p: Option<(&[u8], usize)>| p.map_or(0, |(m, i)| m.as_ptr() as usize + i);
        for p in 0..PAGINAS {
            let a = (p as u32) << 14;
            let p9 = pagina(|a| dir(self.plano9(a)), a);
            let p7 = pagina(|a| dir(self.plano7(a)), a);
            self.pag9[p] = p9;
            self.pag9e[p] = p9;
            self.pag7l[p] = p7;
            self.pag7e[p] = if a < 0x4000 { 0 } else { p7 }; // la BIOS no se escribe
        }
        self.jit_remapear();
    }

    /// Después de cargar un estado: todo lo que se deduce de lo guardado.
    pub fn rearmar(&mut self) {
        self.remapear_vram();
        self.tex_version = self.tex_version.wrapping_add(1);
        self.pal_sucia = true;
        self.audio.salida.clear();
        self.gx.rearmar();
        let (activo, libre) = (self.jit.activo, self.jit.libre);
        self.jit_activar(activo, libre); // el código traducido era de otra memoria; esto también rearma el mapa
    }

    pub fn pedir_irq(&mut self, proc: usize, bit: u32) {
        self.iff[proc] |= 1 << bit;
    }
    pub fn irq_pendiente(&self, proc: usize) -> bool {
        self.ime[proc] & 1 != 0 && self.ie[proc] & self.iff[proc] != 0
    }

    // ------------------------------------------------------------------ VRAM
    /// Recalcula las tablas de páginas de VRAM tras cambiar un VRAMCNT.
    pub fn remapear_vram(&mut self) {
        let antes = (self.tex_slot, self.tex_pal);
        self.pag_bg_a = [u32::MAX; 32];
        self.pag_obj_a = [u32::MAX; 16];
        self.pag_bg_b = [u32::MAX; 8];
        self.pag_obj_b = [u32::MAX; 8];
        self.ext_bg = [[u32::MAX; 4]; 2];
        self.ext_obj = [u32::MAX; 2];
        self.tex_slot = [u32::MAX; 4];
        self.tex_pal = [u32::MAX; 8];
        self.pag_arm7 = [u32::MAX; 16];
        // (desplazamiento dentro de `vram`, tamaño en bytes) de cada banco
        const BANCOS: [(u32, u32); 9] = [
            (0x00000, 0x20000), // A
            (0x20000, 0x20000), // B
            (0x40000, 0x20000), // C
            (0x60000, 0x20000), // D
            (0x80000, 0x10000), // E
            (0x90000, 0x4000),  // F
            (0x94000, 0x4000),  // G
            (0x98000, 0x8000),  // H
            (0xA0000, 0x4000),  // I
        ];
        for b in 0..9 {
            let cnt = self.vramcnt[b];
            if cnt & 0x80 == 0 {
                continue;
            }
            let mst = (cnt & 7) as u32;
            let ofs = ((cnt >> 3) & 3) as u32;
            let (base, tam) = BANCOS[b];
            let paginas = tam / 0x4000;
            for p in 0..paginas {
                let off = base + p * 0x4000;
                match (b, mst) {
                    (0 | 1, 1) | (2 | 3, 1) => {
                        let i = (ofs * 0x20000 / 0x4000 + p) as usize;
                        self.pag_bg_a[i % 32] = off;
                    }
                    (0 | 1, 2) => {
                        let i = ((ofs & 1) * 0x20000 / 0x4000 + p) as usize;
                        self.pag_obj_a[i % 16] = off;
                    }
                    (2, 2) | (3, 2) => {
                        let i = ((ofs & 1) * 0x20000 / 0x4000 + p) as usize;
                        self.pag_arm7[i % 16] = off;
                    }
                    (2, 4) => self.pag_bg_b[p as usize % 8] = off,
                    (3, 4) => self.pag_obj_b[p as usize % 8] = off,
                    (4, 4) => {
                        if p < 2 {
                            self.ext_bg[0][(p as usize * 2) % 4] = off;
                            self.ext_bg[0][(p as usize * 2 + 1) % 4] = off + 0x2000;
                        }
                    }
                    (4, 1) => self.pag_bg_a[p as usize % 32] = off,
                    (4, 2) => self.pag_obj_a[p as usize % 16] = off,
                    (5 | 6, 4) => {
                        let r = ((ofs & 1) * 2) as usize;
                        self.ext_bg[0][r] = off;
                        self.ext_bg[0][r + 1] = off + 0x2000;
                    }
                    (5 | 6, 5) => self.ext_obj[0] = off,
                    (0..=3, 3) => {
                        if p == 0 {
                            self.tex_slot[(ofs & 3) as usize] = base;
                        }
                    }
                    (4, 3) => self.tex_pal[p as usize % 8] = off,
                    (5 | 6, 3) => {
                        let i = ((ofs & 1) + (ofs & 2) * 2) as usize;
                        self.tex_pal[i % 8] = off;
                    }
                    (7, 2) => {
                        self.ext_bg[1][(p as usize * 2) % 4] = off;
                        self.ext_bg[1][(p as usize * 2 + 1) % 4] = off + 0x2000;
                    }
                    (8, 3) => self.ext_obj[1] = off,
                    (5 | 6, 1) => {
                        let i = ((ofs & 1) * 0x4000 / 0x4000 + (ofs & 2) * 2) as usize;
                        self.pag_bg_a[i % 32] = off;
                    }
                    (5 | 6, 2) => {
                        let i = ((ofs & 1) + (ofs & 2) * 2) as usize;
                        self.pag_obj_a[i % 16] = off;
                    }
                    (7, 1) => self.pag_bg_b[(p as usize) % 8] = off,
                    (8, 1) => self.pag_bg_b[2] = off,
                    (8, 2) => self.pag_obj_b[p as usize % 8] = off,
                    _ => {}
                }
            }
        }
        if antes != (self.tex_slot, self.tex_pal) {
            self.tex_version = self.tex_version.wrapping_add(1);
        }
    }

    fn vram9_indice(&self, a: u32) -> Option<usize> {
        let off = a & 0x001F_FFFF;
        let pag = (off >> 14) as usize;
        let base = match (a >> 21) & 7 {
            0 => self.pag_bg_a[pag & 31],
            1 => self.pag_bg_b[pag & 7],
            2 => self.pag_obj_a[pag & 15],
            3 => self.pag_obj_b[pag & 7],
            _ => {
                let o = (a & 0x000F_FFFF) as usize;
                return if o < VRAM_TOTAL { Some(o) } else { None };
            }
        };
        if base == u32::MAX {
            None
        } else {
            Some(base as usize + (a & 0x3FFF) as usize)
        }
    }
    fn vram7_indice(&self, a: u32) -> Option<usize> {
        let pag = ((a & 0x3_FFFF) >> 14) as usize;
        let base = self.pag_arm7[pag & 15];
        if base == u32::MAX {
            None
        } else {
            Some(base as usize + (a & 0x3FFF) as usize)
        }
    }

    // ------------------------------------------------------------------ lecturas y escrituras de bytes
    fn indice_wram9(&self, a: u32) -> Option<usize> {
        match self.wramcnt & 3 {
            0 => Some((a & 0x7FFF) as usize),
            1 => Some(0x4000 + (a & 0x3FFF) as usize),
            2 => Some((a & 0x3FFF) as usize),
            _ => None,
        }
    }
    fn indice_wram7(&self, a: u32) -> Option<usize> {
        match self.wramcnt & 3 {
            0 => None,
            1 => Some((a & 0x3FFF) as usize),
            2 => Some(0x4000 + (a & 0x3FFF) as usize),
            _ => Some((a & 0x7FFF) as usize),
        }
    }

    // ------------------------------------------------------------------ memoria plana (acceso rápido)
    /// Región de memoria "plana" del ARM9 que contiene `a` (RAM, WRAM compartida, ITCM, DTCM): bloque y posición.
    #[inline(always)]
    fn plano9(&self, a: u32) -> Option<(&[u8], usize)> {
        if self.dtcm_activa && a.wrapping_sub(self.dtcm_base) < 0x4000 {
            return Some((&self.dtcm, (a - self.dtcm_base) as usize));
        }
        if self.itcm_activa && a < 0x0200_0000 && a < self.itcm_tam.max(0x8000) {
            return Some((&self.itcm, (a & 0x7FFF) as usize));
        }
        match a >> 24 {
            2 => Some((&self.ram, (a as usize) & (RAM - 1))),
            3 => self.indice_wram9(a).map(|i| (&self.wram[..], i)),
            _ => None,
        }
    }
    #[inline(always)]
    fn plano7(&self, a: u32) -> Option<(&[u8], usize)> {
        match a >> 24 {
            0 if a < 0x4000 => Some((&self.bios7, a as usize)),
            2 => Some((&self.ram, (a as usize) & (RAM - 1))),
            3 => {
                if a < 0x0380_0000 {
                    match self.indice_wram7(a) {
                        Some(i) => Some((&self.wram[..], i)),
                        None => Some((&self.wram7, (a & 0xFFFF) as usize)),
                    }
                } else {
                    Some((&self.wram7, (a & 0xFFFF) as usize))
                }
            }
            _ => None,
        }
    }

    fn leer_byte9(&mut self, a: u32) -> u8 {
        if self.dtcm_activa && a.wrapping_sub(self.dtcm_base) < 0x4000 {
            return self.dtcm[(a - self.dtcm_base) as usize];
        }
        if self.itcm_activa && a < self.itcm_tam.max(0x8000) && a < 0x0200_0000 {
            return self.itcm[(a & 0x7FFF) as usize];
        }
        match a >> 24 {
            2 => self.ram[(a as usize) & (RAM - 1)],
            3 => self.indice_wram9(a).map_or(0, |i| self.wram[i]),
            4 => self.io_leer8(0, a),
            5 => self.pal[(a & 0x7FF) as usize],
            6 => self.vram9_indice(a).map_or(0, |i| self.vram[i]),
            7 => self.oam[(a & 0x7FF) as usize],
            0xFF if a >= 0xFFFF_0000 => self.bios9[(a & 0x7FFF) as usize],
            _ => 0,
        }
    }
    fn escribir_byte9(&mut self, a: u32, v: u8) {
        if self.dtcm_activa && a.wrapping_sub(self.dtcm_base) < 0x4000 {
            self.dtcm[(a - self.dtcm_base) as usize] = v;
            return;
        }
        if self.itcm_activa && a < self.itcm_tam.max(0x8000) && a < 0x0200_0000 {
            self.itcm[(a & 0x7FFF) as usize] = v;
            return;
        }
        match a >> 24 {
            2 => self.ram[(a as usize) & (RAM - 1)] = v,
            3 => {
                if let Some(i) = self.indice_wram9(a) {
                    self.wram[i] = v;
                }
            }
            4 => self.io_escribir8(0, a, v),
            // En paleta, VRAM y OAM las escrituras de un byte se ignoran en hardware (salvo VRAM de objetos/fondos: también). Se aceptan por tolerancia.
            5 => {
                self.pal[(a & 0x7FF) as usize] = v;
                self.pal_sucia = true;
            }
            6 => {
                if let Some(i) = self.vram9_indice(a) {
                    self.vram[i] = v;
                }
            }
            7 => self.oam[(a & 0x7FF) as usize] = v,
            _ => {}
        }
    }

    pub(crate) fn leer_byte7(&mut self, a: u32) -> u8 {
        match a >> 24 {
            0 => {
                if a < 0x4000 {
                    self.bios7[a as usize]
                } else {
                    0
                }
            }
            2 => self.ram[(a as usize) & (RAM - 1)],
            3 => {
                if a < 0x0380_0000 {
                    match self.indice_wram7(a) {
                        Some(i) => self.wram[i],
                        None => self.wram7[(a & 0xFFFF) as usize],
                    }
                } else {
                    self.wram7[(a & 0xFFFF) as usize]
                }
            }
            4 => self.io_leer8(1, a),
            6 => self.vram7_indice(a).map_or(0, |i| self.vram[i]),
            _ => 0,
        }
    }
    fn escribir_byte7(&mut self, a: u32, v: u8) {
        match a >> 24 {
            2 => self.ram[(a as usize) & (RAM - 1)] = v,
            3 => {
                if a < 0x0380_0000 {
                    match self.indice_wram7(a) {
                        Some(i) => self.wram[i] = v,
                        None => self.wram7[(a & 0xFFFF) as usize] = v,
                    }
                } else {
                    self.wram7[(a & 0xFFFF) as usize] = v;
                }
            }
            4 => self.io_escribir8(1, a, v),
            6 => {
                if let Some(i) = self.vram7_indice(a) {
                    self.vram[i] = v;
                }
            }
            _ => {}
        }
    }
}

/// Vista del ARM9 sobre el sistema.
pub struct Bus9<'a>(pub &'a mut Sistema);
/// Vista del ARM7 sobre el sistema.
pub struct Bus7<'a>(pub &'a mut Sistema);

macro_rules! pag {
    ($t:expr, $a:expr) => {
        if $a >> 26 == 0 { unsafe { *$t.get_unchecked(($a >> 14) as usize) } } else { 0 }
    };
}

/// Accesos a memoria de un procesador: la parte rápida (RAM y memorias internas, por tabla de páginas) va en línea
/// y lo demás (registros, vídeo, direcciones sin memoria) en funciones aparte.
macro_rules! accesos {
    ($lee:ident, $escribe:ident) => {
        #[inline(always)]
        fn leer8(&mut self, a: u32) -> u8 {
            let p = pag!(self.0.$lee, a);
            if p != 0 { unsafe { *((p + (a & 0x3FFF) as usize) as *const u8) } } else { self.leer8_lento(a) }
        }
        #[inline(always)]
        fn leer16(&mut self, a: u32) -> u16 {
            let p = pag!(self.0.$lee, a);
            if p != 0 {
                u16::from_le(unsafe { std::ptr::read_unaligned((p + (a & 0x3FFE) as usize) as *const u16) })
            } else {
                self.leer16_lento(a & !1)
            }
        }
        #[inline(always)]
        fn leer32(&mut self, a: u32) -> u32 {
            let p = pag!(self.0.$lee, a);
            if p != 0 {
                u32::from_le(unsafe { std::ptr::read_unaligned((p + (a & 0x3FFC) as usize) as *const u32) })
            } else {
                self.leer32_lento(a & !3)
            }
        }
        #[inline(always)]
        fn escribir8(&mut self, a: u32, v: u8) {
            self.0.escr = self.0.escr.wrapping_add(1);
            let p = pag!(self.0.$escribe, a);
            if p != 0 { unsafe { *((p + (a & 0x3FFF) as usize) as *mut u8) = v } } else { self.escribir8_lento(a, v) }
        }
        #[inline(always)]
        fn escribir16(&mut self, a: u32, v: u16) {
            self.0.escr = self.0.escr.wrapping_add(1);
            let p = pag!(self.0.$escribe, a);
            if p != 0 {
                unsafe { std::ptr::write_unaligned((p + (a & 0x3FFE) as usize) as *mut u16, v.to_le()) }
            } else {
                self.escribir16_lento(a & !1, v)
            }
        }
        #[inline(always)]
        fn escribir32(&mut self, a: u32, v: u32) {
            self.0.escr = self.0.escr.wrapping_add(1);
            let p = pag!(self.0.$escribe, a);
            if p != 0 {
                unsafe { std::ptr::write_unaligned((p + (a & 0x3FFC) as usize) as *mut u32, v.to_le()) }
            } else {
                self.escribir32_lento(a & !3, v)
            }
        }
    };
}

/// La otra parte de `accesos!`: direcciones que no son memoria plana.
macro_rules! accesos_lentos {
    ($bus:ident, $proc:literal, $leer:ident, $escribir:ident) => {
        impl $bus<'_> {
            #[inline(never)]
            fn leer8_lento(&mut self, a: u32) -> u8 {
                self.0.$leer(a)
            }
            #[inline(never)]
            fn leer16_lento(&mut self, a: u32) -> u16 {
                if a >> 24 == 4 {
                    return self.0.io_leer16($proc, a);
                }
                self.0.$leer(a) as u16 | (self.0.$leer(a + 1) as u16) << 8
            }
            #[inline(never)]
            fn leer32_lento(&mut self, a: u32) -> u32 {
                if a >> 24 == 4 {
                    return self.0.io_leer32($proc, a);
                }
                self.leer16(a) as u32 | (self.leer16(a + 2) as u32) << 16
            }
            #[inline(never)]
            fn escribir8_lento(&mut self, a: u32, v: u8) {
                if a >> 26 == 0 && self.0.jit.codigo_en[$proc][(a >> 14) as usize] != 0 {
                    return self.0.escribir_codigo($proc, a, &[v]);
                }
                self.0.$escribir(a, v)
            }
            #[inline(never)]
            fn escribir16_lento(&mut self, a: u32, v: u16) {
                if a >> 26 == 0 && self.0.jit.codigo_en[$proc][(a >> 14) as usize] != 0 {
                    return self.0.escribir_codigo($proc, a, &v.to_le_bytes());
                }
                if a >> 24 == 4 {
                    return self.0.io_escribir16($proc, a, v);
                }
                self.0.$escribir(a, v as u8);
                self.0.$escribir(a + 1, (v >> 8) as u8);
            }
            #[inline(never)]
            fn escribir32_lento(&mut self, a: u32, v: u32) {
                if a >> 26 == 0 && self.0.jit.codigo_en[$proc][(a >> 14) as usize] != 0 {
                    return self.0.escribir_codigo($proc, a, &v.to_le_bytes());
                }
                if a >> 24 == 4 {
                    return self.0.io_escribir32($proc, a, v);
                }
                self.escribir16(a, v as u16);
                self.escribir16(a + 2, (v >> 16) as u16);
            }
        }
    };
}
accesos_lentos!(Bus9, 0, leer_byte9, escribir_byte9);
accesos_lentos!(Bus7, 1, leer_byte7, escribir_byte7);

macro_rules! leer_codigo {
    ($p:literal) => {
        #[inline(always)]
        fn codigo16(&mut self, a: u32) -> u16 {
            let (pagina, m) = self.0.codigo[$p];
            if a >> 14 == pagina {
                return u16::from_le(unsafe { std::ptr::read_unaligned((m + (a & 0x3FFE) as usize) as *const u16) });
            }
            self.cambiar_pagina(a);
            self.leer16(a)
        }
        #[inline(always)]
        fn codigo32(&mut self, a: u32) -> u32 {
            let (pagina, m) = self.0.codigo[$p];
            if a >> 14 == pagina {
                return u32::from_le(unsafe { std::ptr::read_unaligned((m + (a & 0x3FFC) as usize) as *const u32) });
            }
            self.cambiar_pagina(a);
            self.leer32(a)
        }
    };
}
macro_rules! cambiar_pagina {
    ($bus:ident, $p:literal, $tabla:ident) => {
        impl $bus<'_> {
            #[inline(never)]
            fn cambiar_pagina(&mut self, a: u32) {
                let m = pag!(self.0.$tabla, a);
                if m != 0 {
                    self.0.codigo[$p] = (a >> 14, m);
                }
            }
        }
    };
}
cambiar_pagina!(Bus9, 0, pag9);
cambiar_pagina!(Bus7, 1, pag7l);

impl Bus for Bus9<'_> {
    leer_codigo!(0);
    accesos!(pag9, pag9e);
    fn swi(&mut self, cpu: &mut crate::Cpu, n: u8) -> bool {
        let dir = self.0.dtcm_base.wrapping_add(0x3FF8);
        crate::bios::llamar(self, cpu, n, true, dir, 0)
    }
    fn cp15_leer(&mut self, cn: u32, cm: u32, op2: u32) -> u32 {
        let s = &mut *self.0;
        match (cn, cm, op2) {
            (0, 0, 0) => 0x4105_9461, // identificación ARM946E-S
            (0, 0, 1) => 0x0F0D_2112, // tamaños de caché
            (1, 0, 0) => s.cp15_control,
            (9, 1, 0) => s.dtcm_reg,
            (9, 1, 1) => s.itcm_reg,
            _ => 0,
        }
    }
    fn cp15_escribir(&mut self, cn: u32, cm: u32, op2: u32, v: u32) {
        let s = &mut *self.0;
        match (cn, cm, op2) {
            (1, 0, 0) => {
                s.cp15_control = v;
                s.dtcm_activa = v & (1 << 16) != 0;
                s.itcm_activa = v & (1 << 18) != 0;
            }
            (9, 1, 0) => {
                s.dtcm_reg = v;
                s.dtcm_base = v & 0xFFFF_F000;
            }
            (9, 1, 1) => {
                s.itcm_reg = v;
                let tam_bits = (v >> 1) & 0x1F;
                s.itcm_tam = if tam_bits >= 3 { 512u32 << tam_bits } else { 0 };
            }
            _ => {}
        }
        if cn == 1 || cn == 9 {
            s.remapear_mem();
        }
    }
}

impl Bus for Bus7<'_> {
    leer_codigo!(1);
    accesos!(pag7l, pag7e);
    fn swi(&mut self, cpu: &mut crate::Cpu, n: u8) -> bool {
        crate::bios::llamar(self, cpu, n, false, 0x0380_FFF8, 0)
    }
}

crate::campos!(Temporizador { contador, recarga, control, resto });
crate::campos!(Dma { origen, destino, cuenta, control, origen_int, destino_int, cuenta_int });
crate::campos!(Sistema {
    ram, wram, wram7, itcm, dtcm, vram, pal, oam, io9, io7, audio, cp15_control, dtcm_base, dtcm_activa, itcm_activa, itcm_tam, dtcm_reg,
    itcm_reg, wramcnt, vramcnt, gx, escr, ime, ie, iff, vcount, dispstat, teclas, extkeyin, tactil, ipc_sync, fifo, fifo_cnt, fifo_ultimo,
    timers, dma, rom_cnt, cart_cmd, cart_buf, cart_dir, cart_resto, div_cnt, div_num, div_den, div_res, div_rem, sqrt_cnt, sqrt_param,
    sqrt_res, powcnt1, ciclos_bus, hblank_flag, halt7, cart_cuenta, guardado, aux_dato, flash_wel, spi_cmd, rtc, vblank_flag, spi_estado,
    spi_cuenta, spi_dir, spi_salida, spi_valor, video,
});
