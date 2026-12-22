//! Motores 2D (A y B): fondos de texto, fondos afines, mapas de bits y objetos, dibujados línea a línea.

use crate::sistema::{leer_io16, Sistema};

pub const ANCHO: usize = 256;
pub const ALTO: usize = 192;

pub struct Video {
    /// Imagen de cada motor (256 × 192, bytes R, G, B, A).
    pub a: Vec<u32>,
    pub b: Vec<u32>,
    /// Punto de referencia afín de cada fondo (BG2 y BG3) por motor.
    pub ref_x: [[i32; 2]; 2],
    pub ref_y: [[i32; 2]; 2],
    /// Paletas ya convertidas: [motor * 512 + (objetos ? 256 : 0) + índice]
    pub pal_cache: Vec<u32>,
}

impl Video {
    pub fn nuevo() -> Video {
        Video { a: vec![0xFF00_0000; ANCHO * ALTO], b: vec![0xFF00_0000; ANCHO * ALTO], ref_x: [[0; 2]; 2], ref_y: [[0; 2]; 2], pal_cache: vec![0; 1024] }
    }
}

fn bgr555(c: u16) -> u32 {
    let r = (c & 31) as u32;
    let g = ((c >> 5) & 31) as u32;
    let b = ((c >> 10) & 31) as u32;
    0xFF00_0000 | (b << 3 | b >> 2) << 16 | (g << 3 | g >> 2) << 8 | (r << 3 | r >> 2)
}

const TRANSPARENTE: u32 = 0;

impl Sistema {
    fn reg16(&self, motor: usize, off: usize) -> u16 {
        leer_io16(&self.io9, motor * 0x1000 + off)
    }
    fn reg32(&self, motor: usize, off: usize) -> u32 {
        self.reg16(motor, off) as u32 | (self.reg16(motor, off + 2) as u32) << 16
    }

    fn vram_fondo(&self, motor: usize, off: u32) -> u8 {
        let base = if motor == 0 { self.pag_bg_a[((off >> 14) & 31) as usize] } else { self.pag_bg_b[((off >> 14) & 7) as usize] };
        if base == u32::MAX {
            0
        } else {
            self.vram[base as usize + (off & 0x3FFF) as usize]
        }
    }
    fn vram_objeto(&self, motor: usize, off: u32) -> u8 {
        let base = if motor == 0 { self.pag_obj_a[((off >> 14) & 15) as usize] } else { self.pag_obj_b[((off >> 14) & 7) as usize] };
        if base == u32::MAX {
            0
        } else {
            self.vram[base as usize + (off & 0x3FFF) as usize]
        }
    }
    /// Color de la paleta extendida de fondos. `None` si el banco no está asignado (el píxel queda transparente).
    fn paleta_ext_fondo(&self, motor: usize, ranura: usize, paleta: usize, c: usize) -> Option<u32> {
        let base = self.ext_bg[motor][ranura & 3];
        if base == u32::MAX {
            return None;
        }
        let o = base as usize + paleta * 512 + c * 2;
        Some(bgr555(self.vram[o] as u16 | (self.vram[o + 1] as u16) << 8))
    }
    fn paleta_ext_objeto(&self, motor: usize, paleta: usize, c: usize) -> Option<u32> {
        let base = self.ext_obj[motor];
        if base == u32::MAX {
            return None;
        }
        let o = base as usize + paleta * 512 + c * 2;
        Some(bgr555(self.vram[o] as u16 | (self.vram[o + 1] as u16) << 8))
    }
    #[inline]
    fn paleta(&self, motor: usize, objeto: bool, i: usize) -> u32 {
        self.video.pal_cache[motor * 512 + if objeto { 256 } else { 0 } + (i & 255)]
    }
    fn reconstruir_paletas(&mut self) {
        for i in 0..1024 {
            let o = i * 2;
            let c = self.pal[o] as u16 | (self.pal[o + 1] as u16) << 8;
            self.video.pal_cache[i] = bgr555(c);
        }
        self.pal_sucia = false;
    }

    /// Reinicia los puntos de referencia afines al empezar un cuadro.
    pub fn video_inicio_cuadro(&mut self) {
        for m in 0..2 {
            for i in 0..2 {
                let base = 0x28 + i * 0x10;
                let x = (self.reg32(m, base) << 4) as i32 >> 4;
                let y = (self.reg32(m, base + 4) << 4) as i32 >> 4;
                self.video.ref_x[m][i] = x;
                self.video.ref_y[m][i] = y;
            }
        }
    }

    /// Dibuja la línea `y` de los dos motores.
    pub fn video_linea(&mut self, y: usize) {
        if self.pal_sucia {
            self.reconstruir_paletas();
        }
        if !self.sin_dibujo {
            if y == 0 && self.gx.malla.activa && self.reg32(0, 0x64) & 0x8000_0000 != 0 {
                // el juego va a guardar la pantalla: necesita los colores del 3D de verdad
                self.gx_completar();
                self.gx.completo = 60;
            }
            for motor in 0..2 {
                self.linea_motor(motor, y);
            }
            self.captura_linea(y);
        }
        // avance de los puntos de referencia afines
        for m in 0..2 {
            for i in 0..2 {
                let base = 0x20 + i * 0x10;
                let pb = self.reg16(m, base + 2) as i16 as i32;
                let pd = self.reg16(m, base + 6) as i16 as i32;
                self.video.ref_x[m][i] += pb;
                self.video.ref_y[m][i] += pd;
            }
        }
    }

    /// Captura de pantalla (DISPCAPCNT, 0x04000064, solo motor A): guarda la línea en un banco de VRAM.
    fn captura_linea(&mut self, y: usize) {
        let cap = self.reg32(0, 0x64);
        if cap & 0x8000_0000 == 0 {
            return;
        }
        let alto = match (cap >> 20) & 3 {
            0 => 64,
            1 => 64,
            2 => 128,
            _ => 192,
        };
        let ancho = if (cap >> 20) & 3 == 0 { 128 } else { 256 };
        if y < alto {
            let dispcnt = self.reg32(0, 0);
            let eva = (cap & 0x1F).min(16);
            let evb = ((cap >> 8) & 0x1F).min(16);
            let banco_dest = ((cap >> 16) & 3) as usize;
            let desp_dest = ((cap >> 18) & 3) as usize * 0x8000;
            let fuente_a_3d = cap & (1 << 24) != 0;
            let fuente_b_fifo = cap & (1 << 25) != 0;
            let desp_b = ((cap >> 26) & 3) as usize * 0x8000;
            let modo = (cap >> 29) & 3;
            let banco_b = ((dispcnt >> 18) & 3) as usize;
            for x in 0..ancho {
                let pa = if fuente_a_3d { self.gx.fb[y * ANCHO + x] } else { self.video.a[y * ANCHO + x] };
                let ao = if fuente_a_3d && pa == 0 { 0 } else { 1 };
                let pb = if fuente_b_fifo {
                    0u16
                } else {
                    let o = banco_b * 0x20000 + ((desp_b + (y * 256 + x) * 2) & 0x1FFFF);
                    self.vram[o] as u16 | (self.vram[o + 1] as u16) << 8
                };
                let c555 = |p: u32| -> u16 { ((p & 0xFF) >> 3) as u16 | (((p >> 8) & 0xFF) >> 3) as u16 * 32 | (((p >> 16) & 0xFF) >> 3) as u16 * 1024 };
                let a555 = c555(pa);
                let rgb = |c: u16, sh: u32| -> u32 { ((c >> sh) & 31) as u32 };
                let r = match modo {
                    0 => a555,
                    1 => pb & 0x7FFF,
                    _ => {
                        let m = |sh: u32| ((rgb(a555, sh) * eva + rgb(pb, sh) * evb) / 16).min(31) as u16;
                        m(0) | m(5) << 5 | m(10) << 10
                    }
                };
                let alfa = if modo == 1 { pb & 0x8000 } else if ao == 1 { 0x8000 } else { 0 };
                let o = banco_dest * 0x20000 + ((desp_dest + (y * 256 + x) * 2) & 0x1FFFF);
                let v = r | alfa;
                self.vram[o] = v as u8;
                self.vram[o + 1] = (v >> 8) as u8;
            }
        }
        if y == 191 {
            self.io9[0x64 + 3] &= 0x7F; // la captura termina al acabar el cuadro
        }
    }

    fn linea_motor(&mut self, motor: usize, y: usize) {
        let dispcnt = self.reg32(motor, 0);
        let modo_pantalla = if motor == 0 { (dispcnt >> 16) & 3 } else { (dispcnt >> 16) & 1 };
        let mut salida = [0xFFFF_FFFFu32; ANCHO];
        let mut peso = [0u8; ANCHO];
        if dispcnt & 0x80 == 0 {
            match modo_pantalla {
                1 => self.componer(motor, y, dispcnt, &mut salida, &mut peso),
                2 if motor == 0 => {
                    let banco = ((dispcnt >> 18) & 3) as usize;
                    let base = banco * 0x20000 + y * ANCHO * 2;
                    for x in 0..ANCHO {
                        let c = self.vram[base + x * 2] as u16 | (self.vram[base + x * 2 + 1] as u16) << 8;
                        salida[x] = bgr555(c);
                    }
                }
                _ => {}
            }
        }
        // brillo maestro
        let mb = self.reg16(motor, 0x6C);
        let factor = (mb & 0x1F).min(16) as u32;
        match mb >> 14 {
            1 if factor > 0 => {
                for p in salida.iter_mut() {
                    *p = mezclar_brillo(*p, factor, true);
                }
            }
            2 if factor > 0 => {
                for p in salida.iter_mut() {
                    *p = mezclar_brillo(*p, factor, false);
                }
            }
            _ => {}
        }
        if motor == 0 && self.gx.malla.activa {
            let queda = if matches!(mb >> 14, 1 | 2) { 16 - factor } else { 16 };
            self.gx.malla.linea(y, &salida, &self.gx.fb[y * ANCHO..(y + 1) * ANCHO], &peso, queda);
        }
        let destino = if motor == 0 { &mut self.video.a } else { &mut self.video.b };
        destino[y * ANCHO..(y + 1) * ANCHO].copy_from_slice(&salida);
    }

    /// `peso`: cuánto del color final de cada píxel viene del 3D (0..16). Solo se llena si la GPU dibuja la escena.
    fn componer(&mut self, motor: usize, y: usize, dispcnt: u32, salida: &mut [u32; ANCHO], peso: &mut [u8; ANCHO]) {
        let con_peso = motor == 0 && dispcnt & 0x108 == 0x108 && self.gx.malla.activa;
        let modo_bg = dispcnt & 7;
        let mut fondos: [[u32; ANCHO]; 4] = [[TRANSPARENTE; ANCHO]; 4];
        let mut prio = [0u8; 4];
        for bg in 0..4 {
            prio[bg] = (self.reg16(motor, 0x08 + bg * 2) & 3) as u8;
            if dispcnt & (0x100 << bg) == 0 {
                continue;
            }
            if bg == 0 && dispcnt & 8 != 0 && motor == 0 {
                let f = &self.gx.fb[y * ANCHO..(y + 1) * ANCHO];
                fondos[0].copy_from_slice(f);
                continue;
            }
            // Tipo de fondo según el modo (GBATEK): 0 texto, 1 afín (mapa de 8 bits), 2 extendido, 3 mapa de bits grande
            let tipo = match (modo_bg, bg) {
                (1, 3) | (2, 2) | (2, 3) | (4, 2) => 1,
                (3, 3) | (4, 3) | (5, 2) | (5, 3) => 2,
                (6, 2) => 3,
                _ => 0,
            };
            match tipo {
                0 => { let _t = crate::Reloj::now(); self.linea_texto(motor, bg, y, dispcnt, &mut fondos[bg]); self.perf[3] += _t.elapsed().as_nanos() as u64; },
                1 => { let _t = crate::Reloj::now(); self.linea_afin(motor, bg, y, dispcnt, &mut fondos[bg], false, false); self.perf[4] += _t.elapsed().as_nanos() as u64; },
                2 => {
                    let cnt = self.reg16(motor, 0x08 + bg * 2);
                    if cnt & 0x80 != 0 {
                        { let _t = crate::Reloj::now(); self.linea_afin(motor, bg, y, dispcnt, &mut fondos[bg], true, false); self.perf[4] += _t.elapsed().as_nanos() as u64; }
                    } else {
                        { let _t = crate::Reloj::now(); self.linea_afin(motor, bg, y, dispcnt, &mut fondos[bg], false, true); self.perf[4] += _t.elapsed().as_nanos() as u64; }
                    }
                }
                _ => { let _t = crate::Reloj::now(); self.linea_afin(motor, bg, y, dispcnt, &mut fondos[bg], true, false); self.perf[4] += _t.elapsed().as_nanos() as u64; },
            }
        }
        let mut objetos = [(TRANSPARENTE, 4u8); ANCHO];
        if dispcnt & 0x1000 != 0 {
            { let _t = crate::Reloj::now(); self.linea_objetos(motor, y, dispcnt, &mut objetos); self.perf[5] += _t.elapsed().as_nanos() as u64; }
        }
        let _tc = crate::Reloj::now();
        let fondo = self.paleta(motor, false, 0);
        let bldcnt = self.reg16(motor, 0x50) as u32;
        let modo_efecto = (bldcnt >> 6) & 3;
        let hay_ventanas = dispcnt & 0xE000 != 0;
        if modo_efecto == 0 && !hay_ventanas {
            for p in salida.iter_mut() {
                *p = fondo;
            }
            // de menor a mayor prioridad; a igual prioridad el objeto queda sobre los fondos y el fondo 0 sobre el 3
            for p in (0..4u8).rev() {
                for bg in (0..4).rev() {
                    if prio[bg] == p && dispcnt & (0x100 << bg) != 0 {
                        let f = &fondos[bg];
                        for x in 0..ANCHO {
                            if f[x] != TRANSPARENTE {
                                salida[x] = f[x];
                            }
                        }
                    }
                }
                if dispcnt & 0x1000 != 0 {
                    for x in 0..ANCHO {
                        if objetos[x].0 != TRANSPARENTE && objetos[x].1 == p {
                            salida[x] = objetos[x].0;
                        }
                    }
                }
            }
            if con_peso {
                for x in 0..ANCHO {
                    if fondos[0][x] != TRANSPARENTE && salida[x] == fondos[0][x] {
                        peso[x] = 16;
                    }
                }
            }
            self.perf[6] += _tc.elapsed().as_nanos() as u64;
            return;
        }
        self.perf[9] += 1;

        // Camino completo: ventanas y efectos de mezcla (BLDCNT/BLDALPHA/BLDY).
        let mascara_ventana = self.mascara_ventanas(motor, y, dispcnt);
        let alfa = self.reg16(motor, 0x52) as u32;
        let eva = (alfa & 0x1F).min(16);
        let evb = ((alfa >> 8) & 0x1F).min(16);
        let evy = (self.reg16(motor, 0x54) as u32 & 0x1F).min(16);
        let objetivo1 = bldcnt & 0x3F;
        let objetivo2 = (bldcnt >> 8) & 0x3F;
        // fondos visibles ordenados por prioridad (y por número a igual prioridad)
        let mut orden: [(usize, u8); 4] = [(0, 0); 4];
        let mut nord = 0;
        for p in 0..4u8 {
            for bg in 0..4 {
                if prio[bg] == p && dispcnt & (0x100 << bg) != 0 {
                    orden[nord] = (bg, p);
                    nord += 1;
                }
            }
        }
        let orden = &orden[..nord];
        let hay_obj = dispcnt & 0x1000 != 0;
        for x in 0..ANCHO {
            let wf = mascara_ventana[x] as u32;
            let (oc, op) = objetos[x];
            let mut obj_pend = hay_obj && wf & 0x10 != 0 && oc != TRANSPARENTE;
            // las dos capas visibles más altas: (color, bit de capa)
            let mut sup: [(u32, u32); 2] = [(fondo, 0x20), (fondo, 0x20)];
            let mut n = 0;
            'busca: {
                for &(bg, pr) in orden {
                    if obj_pend && op <= pr {
                        obj_pend = false;
                        sup[n] = (oc, 0x10);
                        n += 1;
                        if n == 2 {
                            break 'busca;
                        }
                    }
                    let cb = fondos[bg][x];
                    if cb != TRANSPARENTE && wf & (1 << bg) != 0 {
                        sup[n] = (cb, 1 << bg);
                        n += 1;
                        if n == 2 {
                            break 'busca;
                        }
                    }
                }
                if obj_pend {
                    sup[n] = (oc, 0x10);
                }
            }
            let (mut c, capa) = sup[0];
            let mut p3 = if capa == 1 { 16 } else { 0 };
            if wf & 0x20 != 0 && objetivo1 & capa != 0 {
                match modo_efecto {
                    1 if objetivo2 & sup[1].1 != 0 => {
                        c = mezcla_alfa(c, sup[1].0, eva, evb);
                        p3 = if capa == 1 { eva } else if sup[1].1 == 1 { evb } else { 0 };
                    }
                    2 | 3 => {
                        c = mezclar_brillo(c, evy, modo_efecto == 2);
                        p3 = p3 * (16 - evy) / 16;
                    }
                    _ => {}
                }
            }
            if con_peso {
                peso[x] = p3 as u8;
            }
            salida[x] = c;
        }
        self.perf[6] += _tc.elapsed().as_nanos() as u64;
    }

    /// Para cada píxel de la línea: bits 0-3 fondos, 4 objetos, 5 efectos permitidos.
    fn mascara_ventanas(&self, motor: usize, y: usize, dispcnt: u32) -> [u8; ANCHO] {
        let mut m = [0x3Fu8; ANCHO];
        if dispcnt & 0xE000 == 0 {
            return m;
        }
        let winin = self.reg16(motor, 0x48) as u32;
        let winout = self.reg16(motor, 0x4A) as u32;
        let fuera = (winout & 0x3F) as u8;
        for p in m.iter_mut() {
            *p = fuera;
        }
        // la ventana 0 manda sobre la 1
        for w in (0..2).rev() {
            if dispcnt & (0x2000 << w) == 0 {
                continue;
            }
            let h = self.reg16(motor, 0x40 + w * 2) as usize;
            let v = self.reg16(motor, 0x44 + w * 2) as usize;
            let (x1, mut x2) = (h >> 8, h & 0xFF);
            let (y1, mut y2) = (v >> 8, v & 0xFF);
            if x2 > ANCHO || x1 > x2 {
                x2 = ANCHO;
            }
            if y2 > 192 || y1 > y2 {
                y2 = 192;
            }
            if y < y1 || y >= y2 {
                continue;
            }
            let flags = ((winin >> (w * 8)) & 0x3F) as u8;
            for x in x1..x2.min(ANCHO) {
                m[x] = flags;
            }
        }
        m
    }

    /// Trozo de VRAM de fondos desde `off` hasta el final de su página de 16 KB.
    #[inline]
    fn trozo_fondo(&self, motor: usize, off: u32) -> Option<&[u8]> {
        let base = if motor == 0 { self.pag_bg_a[((off >> 14) & 31) as usize] } else { self.pag_bg_b[((off >> 14) & 7) as usize] };
        if base == u32::MAX {
            None
        } else {
            let o = (off & 0x3FFF) as usize;
            Some(&self.vram[base as usize + o..base as usize + 0x4000])
        }
    }

    fn linea_texto(&self, motor: usize, bg: usize, y: usize, dispcnt: u32, linea: &mut [u32; ANCHO]) {
        let cnt = self.reg16(motor, 0x08 + bg * 2) as u32;
        let hofs = (self.reg16(motor, 0x10 + bg * 4) & 0x1FF) as u32;
        let vofs = (self.reg16(motor, 0x12 + bg * 4) & 0x1FF) as u32;
        let base_car = ((dispcnt >> 24) & 7) * 0x10000 + ((cnt >> 2) & 15) * 0x4000;
        let base_map = ((dispcnt >> 27) & 7) * 0x10000 + ((cnt >> 8) & 31) * 0x800;
        let color256 = cnt & 0x80 != 0;
        let tam = (cnt >> 14) & 3;
        let ancho_mapa = if tam & 1 != 0 { 512 } else { 256 };
        let alto_mapa = if tam & 2 != 0 { 512 } else { 256 };
        let py = (y as u32 + vofs) & (alto_mapa - 1);
        let ext = dispcnt & 0x4000_0000 != 0;
        let ranura = if bg < 2 && cnt & 0x2000 != 0 { bg + 2 } else { bg };
        let mut x = 0usize;
        let mut px = hofs & (ancho_mapa - 1);
        while x < ANCHO {
            let ix = (px & 7) as usize;
            let n = (8 - ix).min(ANCHO - x);
            let mut bloque = 0;
            if px >= 256 {
                bloque += 1;
            }
            if py >= 256 {
                bloque += if ancho_mapa == 512 { 2 } else { 1 };
            }
            let tx = (px & 255) >> 3;
            let ty = (py & 255) >> 3;
            let dir = base_map + bloque * 0x800 + (ty * 32 + tx) * 2;
            if let Some(m) = self.trozo_fondo(motor, dir) {
                let entrada = m[0] as u32 | (m[1] as u32) << 8;
                let tile = entrada & 0x3FF;
                let mut cy = py & 7;
                if entrada & 0x800 != 0 {
                    cy = 7 - cy;
                }
                let hflip = entrada & 0x400 != 0;
                if color256 {
                    if let Some(t) = self.trozo_fondo(motor, base_car + tile * 64 + cy * 8) {
                        for k in 0..n {
                            let cx = if hflip { 7 - (ix + k) } else { ix + k };
                            let c = t[cx] as usize;
                            if c != 0 {
                                if ext {
                                    if let Some(col) = self.paleta_ext_fondo(motor, ranura, (entrada >> 12) as usize, c) {
                                        linea[x + k] = col;
                                    }
                                } else {
                                    linea[x + k] = self.paleta(motor, false, c);
                                }
                            }
                        }
                    }
                } else if let Some(t) = self.trozo_fondo(motor, base_car + tile * 32 + cy * 4) {
                    let pb = (entrada >> 12) as usize * 16;
                    for k in 0..n {
                        let cx = if hflip { 7 - (ix + k) } else { ix + k };
                        let b = t[cx >> 1];
                        let c = if cx & 1 != 0 { b >> 4 } else { b & 15 } as usize;
                        if c != 0 {
                            linea[x + k] = self.paleta(motor, false, pb + c);
                        }
                    }
                }
            }
            x += n;
            px = (px + n as u32) & (ancho_mapa - 1);
        }
    }

    fn linea_afin(&self, motor: usize, bg: usize, y: usize, dispcnt: u32, linea: &mut [u32; ANCHO], bitmap: bool, mapa16: bool) {
        let cnt = self.reg16(motor, 0x08 + bg * 2) as u32;
        let i = bg - 2;
        let base = 0x20 + i * 0x10;
        let pa = self.reg16(motor, base) as i16 as i32;
        let pc = self.reg16(motor, base + 4) as i16 as i32;
        let mut rx = self.video.ref_x[motor][i];
        let mut ry = self.video.ref_y[motor][i];
        let _ = y;
        let envolver = cnt & 0x2000 != 0;
        if bitmap {
            let tam = (cnt >> 14) & 3;
            let (w, h): (i32, i32) = match tam {
                0 => (128, 128),
                1 => (256, 256),
                2 => (512, 256),
                _ => (512, 512),
            };
            let base_map = ((cnt >> 8) & 31) * 0x4000;
            let directo = cnt & 4 != 0;
            if pa == 256 && pc == 0 {
                // sin rotación ni escala: la línea es un tramo recto del mapa de bits
                let mut py = ry >> 8;
                if py < 0 || py >= h {
                    if !envolver {
                        return;
                    }
                    py = py.rem_euclid(h);
                }
                let px0 = rx >> 8;
                let bpp = if directo { 2 } else { 1 };
                let mut x = 0i32;
                while x < ANCHO as i32 {
                    let mut px = px0 + x;
                    if px < 0 || px >= w {
                        if !envolver {
                            if px < 0 {
                                x += -px;
                                continue;
                            }
                            break;
                        }
                        px = px.rem_euclid(w);
                    }
                    let tramo = (ANCHO as i32 - x).min(w - px);
                    let dir = base_map + ((py * w + px) * bpp) as u32;
                    if let Some(m) = self.trozo_fondo(motor, dir) {
                        for k in 0..tramo as usize {
                            if directo {
                                let c = m[k * 2] as u16 | (m[k * 2 + 1] as u16) << 8;
                                if c & 0x8000 != 0 {
                                    linea[x as usize + k] = bgr555(c);
                                }
                            } else if m[k] != 0 {
                                linea[x as usize + k] = self.paleta(motor, false, m[k] as usize);
                            }
                        }
                    }
                    x += tramo;
                }
                return;
            }
            for x in 0..ANCHO {
                let (mut px, mut py) = (rx >> 8, ry >> 8);
                rx += pa;
                ry += pc;
                if px < 0 || py < 0 || px >= w || py >= h {
                    if !envolver {
                        continue;
                    }
                    px = px.rem_euclid(w);
                    py = py.rem_euclid(h);
                }
                if directo {
                    let dir = base_map + ((py * w + px) * 2) as u32;
                    let c = self.vram_fondo(motor, dir) as u16 | (self.vram_fondo(motor, dir + 1) as u16) << 8;
                    if c & 0x8000 != 0 {
                        linea[x] = bgr555(c);
                    }
                } else {
                    let c = self.vram_fondo(motor, base_map + (py * w + px) as u32) as usize;
                    if c != 0 {
                        linea[x] = self.paleta(motor, false, c);
                    }
                }
            }
            return;
        }
        // fondo afín de 8 bits: mapa de bytes con números de baldosa
        let lado: i32 = 128 << ((cnt >> 14) & 3);
        let base_car = ((dispcnt >> 24) & 7) * 0x10000 + ((cnt >> 2) & 15) * 0x4000;
        let base_map = ((dispcnt >> 27) & 7) * 0x10000 + ((cnt >> 8) & 31) * 0x800;
        let (mut ult_clave, mut ult_e) = (-1i32, 0u32);
        for x in 0..ANCHO {
            let (mut px, mut py) = (rx >> 8, ry >> 8);
            rx += pa;
            ry += pc;
            if px < 0 || py < 0 || px >= lado || py >= lado {
                if !envolver {
                    continue;
                }
                px = px.rem_euclid(lado);
                py = py.rem_euclid(lado);
            }
            if mapa16 {
                let clave = (py / 8) * (lado / 8) + px / 8;
                if clave != ult_clave {
                    let d = base_map + (clave * 2) as u32;
                    ult_e = self.vram_fondo(motor, d) as u32 | (self.vram_fondo(motor, d + 1) as u32) << 8;
                    ult_clave = clave;
                }
                let e = ult_e;
                let (mut cx, mut cy) = ((px & 7) as u32, (py & 7) as u32);
                if e & 0x400 != 0 {
                    cx = 7 - cx;
                }
                if e & 0x800 != 0 {
                    cy = 7 - cy;
                }
                let c = self.vram_fondo(motor, base_car + (e & 0x3FF) * 64 + cy * 8 + cx) as usize;
                if c != 0 {
                    if dispcnt & 0x4000_0000 != 0 {
                        if let Some(col) = self.paleta_ext_fondo(motor, bg, (e >> 12) as usize, c) {
                            linea[x] = col;
                        }
                    } else {
                        linea[x] = self.paleta(motor, false, c);
                    }
                }
                continue;
            }
            let tile = self.vram_fondo(motor, base_map + ((py / 8) * (lado / 8) + px / 8) as u32) as u32;
            let c = self.vram_fondo(motor, base_car + tile * 64 + ((py & 7) * 8 + (px & 7)) as u32) as usize;
            if c != 0 {
                linea[x] = self.paleta(motor, false, c);
            }
        }
    }

    fn linea_objetos(&self, motor: usize, y: usize, dispcnt: u32, linea: &mut [(u32, u8); ANCHO]) {
        const TAMANOS: [[(i32, i32); 4]; 3] = [
            [(8, 8), (16, 16), (32, 32), (64, 64)],
            [(16, 8), (32, 8), (32, 16), (64, 32)],
            [(8, 16), (8, 32), (16, 32), (32, 64)],
        ];
        let mapeo_1d = dispcnt & 0x10 != 0;
        let limite = if mapeo_1d { 32u32 << ((dispcnt >> 20) & 3) } else { 32 };
        // Se recorre al revés para que el objeto de menor índice quede arriba a igual prioridad
        for n in (0..128).rev() {
            let o = n * 8;
            let a0 = self.oam[motor * 0x400 + o] as u32 | (self.oam[motor * 0x400 + o + 1] as u32) << 8;
            let a1 = self.oam[motor * 0x400 + o + 2] as u32 | (self.oam[motor * 0x400 + o + 3] as u32) << 8;
            let a2 = self.oam[motor * 0x400 + o + 4] as u32 | (self.oam[motor * 0x400 + o + 5] as u32) << 8;
            let rotacion = a0 & 0x100 != 0;
            if !rotacion && a0 & 0x200 != 0 {
                continue; // desactivado
            }
            let modo = (a0 >> 10) & 3;
            if modo == 2 {
                continue; // ventana de objetos: pendiente
            }
            let forma = ((a0 >> 14) & 3) as usize;
            if forma == 3 {
                continue;
            }
            let (w, h) = TAMANOS[forma][((a1 >> 14) & 3) as usize];
            let (caja_w, caja_h) = if rotacion && a0 & 0x200 != 0 { (w * 2, h * 2) } else { (w, h) };
            let oy = (a0 & 0xFF) as i32;
            let mut dy = y as i32 - oy;
            if dy < 0 {
                dy += 256;
            }
            if dy >= caja_h {
                continue;
            }
            let mut ox = (a1 & 0x1FF) as i32;
            if ox >= 256 {
                ox -= 512;
            }
            let color256 = a0 & 0x2000 != 0;
            let prioridad = ((a2 >> 10) & 3) as u8;
            let tile = a2 & 0x3FF;
            let paleta_idx = (a2 >> 12) as usize;
            let (hflip, vflip) = (a1 & 0x1000 != 0 && !rotacion, a1 & 0x2000 != 0 && !rotacion);
            // matriz afín
            let (pa, pb, pc, pd) = if rotacion {
                let g = ((a1 >> 9) & 31) as usize * 32;
                let leer = |k: usize| -> i32 {
                    let p = motor * 0x400 + g + k * 8 + 6;
                    (self.oam[p] as u16 | (self.oam[p + 1] as u16) << 8) as i16 as i32
                };
                (leer(0), leer(1), leer(2), leer(3))
            } else {
                (0x100, 0, 0, 0x100)
            };
            for sx in 0..caja_w {
                let px = ox + sx;
                if !(0..ANCHO as i32).contains(&px) {
                    continue;
                }
                // coordenadas dentro de la imagen del objeto
                let (mut tx, mut ty);
                if rotacion {
                    let cx = sx - caja_w / 2;
                    let cy = dy - caja_h / 2;
                    tx = ((pa * cx + pb * cy) >> 8) + w / 2;
                    ty = ((pc * cx + pd * cy) >> 8) + h / 2;
                    if tx < 0 || ty < 0 || tx >= w || ty >= h {
                        continue;
                    }
                } else {
                    tx = sx;
                    ty = dy;
                    if hflip {
                        tx = w - 1 - tx;
                    }
                    if vflip {
                        ty = h - 1 - ty;
                    }
                }
                let (bx, by) = ((tx / 8) as u32, (ty / 8) as u32);
                let numero = if mapeo_1d {
                    tile * (limite / 32) * 0 + 0 // reemplazado más abajo
                } else {
                    0
                };
                let _ = numero;
                let c = if modo == 3 {
                    // objeto de mapa de bits: color directo de 16 bits, bit 15 = opaco
                    let (base, paso) = if dispcnt & 0x40 != 0 {
                        ((tile << (7 + ((dispcnt >> 22) & 1))) as u32, (w * 2) as u32)
                    } else if dispcnt & 0x20 != 0 {
                        (((tile & 0x1F) * 0x10 + (tile & 0x3E0) * 0x80) as u32, 512u32)
                    } else {
                        (((tile & 0xF) * 0x10 + (tile & 0x3F0) * 0x80) as u32, 256u32)
                    };
                    let dir = base + ty as u32 * paso + tx as u32 * 2;
                    let c16 = self.vram_objeto(motor, dir) as u16 | (self.vram_objeto(motor, dir + 1) as u16) << 8;
                    if c16 & 0x8000 == 0 { None } else { Some(bgr555(c16)) }
                } else if color256 {
                    let dir = if mapeo_1d {
                        tile * limite + (by * (w as u32 / 8) + bx) * 64
                    } else {
                        (tile & !1) * 32 + by * 1024 + bx * 64
                    };
                    let c = self.vram_objeto(motor, dir + ((ty & 7) * 8 + (tx & 7)) as u32) as usize;
                    if c == 0 {
                        None
                    } else if dispcnt & 0x8000_0000 != 0 {
                        self.paleta_ext_objeto(motor, paleta_idx, c)
                    } else {
                        Some(self.paleta(motor, true, c))
                    }
                } else {
                    let dir = if mapeo_1d {
                        tile * limite + (by * (w as u32 / 8) + bx) * 32
                    } else {
                        tile * 32 + by * 1024 + bx * 32
                    };
                    let b = self.vram_objeto(motor, dir + ((ty & 7) * 4 + (tx & 7) / 2) as u32);
                    let c = if tx & 1 != 0 { b >> 4 } else { b & 15 } as usize;
                    if c == 0 { None } else { Some(self.paleta(motor, true, paleta_idx * 16 + c)) }
                };
                if let Some(col) = c {
                    let actual = linea[px as usize];
                    if actual.0 == TRANSPARENTE || prioridad <= actual.1 {
                        linea[px as usize] = (col, prioridad);
                    }
                }
            }
        }
    }
}

fn mezclar_brillo(c: u32, f: u32, aclarar: bool) -> u32 {
    let canal = |v: u32| -> u32 {
        if aclarar {
            v + ((255 - v) * f) / 16
        } else {
            v - (v * f) / 16
        }
    };
    0xFF00_0000 | canal((c >> 16) & 0xFF) << 16 | canal((c >> 8) & 0xFF) << 8 | canal(c & 0xFF)
}

fn mezcla_alfa(a: u32, b: u32, eva: u32, evb: u32) -> u32 {
    let canal = |s: u32| -> u32 { (((a >> s) & 0xFF) * eva + ((b >> s) & 0xFF) * evb) / 16 };
    0xFF00_0000 | canal(16).min(255) << 16 | canal(8).min(255) << 8 | canal(0).min(255)
}
