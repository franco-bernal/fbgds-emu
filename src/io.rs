//! Registros de entrada/salida (0x04000000 y 0x04100000) de los dos procesadores.

use crate::sistema::{Bus7, Bus9, Sistema};
use crate::Bus;

pub const IRQ_VBLANK: u32 = 0;
pub const IRQ_HBLANK: u32 = 1;
pub const IRQ_VCOUNT: u32 = 2;
pub const IRQ_TIMER0: u32 = 3;
pub const IRQ_DMA0: u32 = 8;
pub const IRQ_TECLAS: u32 = 12;
pub const IRQ_IPC_SYNC: u32 = 16;
pub const IRQ_IPC_ENVIO_VACIO: u32 = 17;
pub const IRQ_IPC_RECIBO: u32 = 18;
pub const IRQ_CART: u32 = 19;
pub const IRQ_GEOMETRIA: u32 = 21;

fn crudo16(io: &[u8], off: usize) -> u16 {
    io[off] as u16 | (io[off + 1] as u16) << 8
}
fn crudo32(io: &[u8], off: usize) -> u32 {
    crudo16(io, off) as u32 | (crudo16(io, off + 2) as u32) << 16
}

impl Sistema {
    fn io(&mut self, proc: usize) -> &mut Vec<u8> {
        if proc == 0 {
            &mut self.io9
        } else {
            &mut self.io7
        }
    }

    // ------------------------------------------------------------------ lecturas
    pub fn io_leer32(&mut self, proc: usize, a: u32) -> u32 {
        if a == 0x0410_0000 {
            self.escr = self.escr.wrapping_add(1);
            return self.fifo_recibir(proc);
        }
        if a == 0x0410_0010 {
            self.escr = self.escr.wrapping_add(1);
            return self.cart_leer_dato();
        }
        if a >> 20 == 0x041 {
            return 0;
        }
        self.io_leer16(proc, a) as u32 | (self.io_leer16(proc, a + 2) as u32) << 16
    }

    pub fn io_leer8(&mut self, proc: usize, a: u32) -> u8 {
        let v = self.io_leer16(proc, a & !1);
        if a & 1 != 0 { (v >> 8) as u8 } else { v as u8 }
    }

    pub fn io_leer16(&mut self, proc: usize, a: u32) -> u16 {
        if let Some(t) = self.traza.as_mut() {
            *t.entry((proc, a & !1, false)).or_insert(0) += 1;
        }
        if a >> 20 == 0x041 {
            return (self.io_leer32(proc, a & !3) >> ((a & 2) * 8)) as u16;
        }
        let off = (a & 0x1FFE) as usize;
        match off {
            0x004 => {
                let d = self.dispstat[proc];
                let vc = (d >> 8) | ((d & 0x80) << 1);
                let coincide = self.vcount == vc;
                (d & 0xFFB8) | (self.vblank_flag as u16) | (self.hblank_flag as u16) << 1 | (coincide as u16) << 2
            }
            0x006 => self.vcount,
            0x130 => self.teclas,
            0x136 if proc == 1 => {
                let mut v = self.extkeyin;
                if self.tactil.is_some() {
                    v &= !0x40; // lápiz apoyado (bit 6 de EXTKEYIN en ARM7: 0 = tocando)
                }
                v
            }
            0x180 => (self.ipc_sync[1 - proc] >> 8) & 0xF | (self.ipc_sync[proc] & 0x6F00),
            0x184 => self.fifo_estado(proc),
            0x208 => self.ime[proc] as u16,
            0x210 => self.ie[proc] as u16,
            0x212 => (self.ie[proc] >> 16) as u16,
            0x214 => self.iff[proc] as u16,
            0x216 => (self.iff[proc] >> 16) as u16,
            0x100 | 0x104 | 0x108 | 0x10C => self.timers[proc][(off - 0x100) / 4].contador,
            0x102 | 0x106 | 0x10A | 0x10E => self.timers[proc][(off - 0x102) / 4].control,
            0x138 if proc == 1 => self.rtc_leer(),
            0x1A4 => self.rom_cnt as u16,
            0x1A6 => (self.rom_cnt >> 16) as u16,
            0x1C2 if proc == 1 => self.spi_leer(),
            0x240 if proc == 1 => {
                // VRAMSTAT (bit 0: C en ARM7, bit 1: D en ARM7) y WRAMSTAT (byte alto)
                let c = (self.vramcnt[2] & 0x87 == 0x82) as u16;
                let d = (self.vramcnt[3] & 0x87 == 0x82) as u16;
                (c | d << 1) | (self.wramcnt as u16) << 8
            }
            0x280 => self.div_cnt,
            0x2B0 => self.sqrt_cnt,
            0x304 => self.powcnt1,
            0x1A0 => crudo16(self.io(proc), off) & !0x0080, // AUXSPICNT: la transferencia es instantánea (nunca ocupado)
            0x1A2 => self.aux_dato as u16,
            // GXSTAT (sin motor 3D): cola de comandos vacía y menos de la mitad llena, motor libre
            0x600 if proc == 0 => (self.gx.caja_ok as u16) << 1,
            0x640..=0x67E if proc == 0 => (self.gx.leer_clip((off - 0x640) / 4) >> ((off & 2) * 8)) as u16,
            0x680..=0x6A2 if proc == 0 => (self.gx.leer_vec((off - 0x680) / 4) >> ((off & 2) * 8)) as u16,
            0x602 if proc == 0 => 0x0600 | (crudo16(self.io(proc), 0x602) & 0xC000),
            _ => crudo16(self.io(proc), off),
        }
    }

    // ------------------------------------------------------------------ escrituras
    pub fn io_escribir32(&mut self, proc: usize, a: u32, v: u32) {
        if a == 0x0400_0188 {
            self.fifo_enviar(proc, v);
            return;
        }
        if a >> 20 == 0x041 {
            return;
        }
        if proc == 0 && (a & !0x3F) == 0x0400_0400 {
            self.gx.escribir_fifo(v);
            self.gx_revisar();
            return;
        }
        if proc == 0 && (0x0400_0440..0x0400_0600).contains(&a) {
            self.gx.escribir_directo(a, v);
            self.gx_revisar();
            return;
        }
        if a & 0x1FFF == 0x214 {
            self.iff[proc] &= !v; // IF: escribir 1 apaga el bit
            self.nivel_gx(proc);
            return;
        }
        self.io_escribir16(proc, a, v as u16);
        self.io_escribir16(proc, a + 2, (v >> 16) as u16);
    }

    /// Si el motor 3D recibió SWAP_BUFFERS, deja la escena en espera hasta el siguiente VBlank.
    fn gx_revisar(&mut self) {
        if self.gx.swap_pendiente {
            self.gx.swap_pendiente = false;
            self.gx.tomar_swap();
        }
    }

    /// Dibuja completa la escena que solo tenía marcada la cobertura (ver `Gx::completar`).
    pub fn gx_completar(&mut self) {
        let mem = crate::gx::MemTex { vram: &self.vram, slot: self.tex_slot, paleta: self.tex_pal, version: self.tex_version };
        self.gx.completar(&mem);
    }

    /// Al empezar el VBlank se dibuja la escena que pidió el juego con SWAP_BUFFERS.
    pub fn gx_vblank(&mut self) {
        if (self.gx.esc > 1 || !self.hd_a.is_empty()) && !self.sin_dibujo {
            self.componer_hd();
        }
        if self.gx.malla.activa && !self.sin_dibujo {
            self.gx.malla.cerrar_cuadro();
        }
        if !self.gx.swap_listo {
            return;
        }
        if self.sin_dibujo {
            return; // queda pendiente para el próximo cuadro que se dibuje
        }
        let guardada = self.gx.sacar_swap();
        let mem = crate::gx::MemTex { vram: &self.vram, slot: self.tex_slot, paleta: self.tex_pal, version: self.tex_version };
        let d3 = u32::from_le_bytes([self.io9[0x60], self.io9[0x61], self.io9[0x62], self.io9[0x63]]);
        let cc = u32::from_le_bytes([self.io9[0x350], self.io9[0x351], self.io9[0x352], self.io9[0x353]]);
        #[cfg(not(target_arch = "wasm32"))]
        let t0 = crate::Reloj::now();
        self.gx.fijar_regs(&self.io9);
        self.gx.renderizar(&mem, d3, cc);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.perf[2] += t0.elapsed().as_nanos() as u64;
        }
        self.gx.restaurar_lista(guardada);
    }

    /// Imágenes ampliadas ×2 de las dos pantallas: el 2D con suavizado de diagonales (EPX) y, si el 3D se dibuja en
    /// alta definición, donde la capa visible del motor A es el 3D (el píxel coincide con el 3D nativo) se usa esa imagen.
    fn componer_hd(&mut self) {
        let hd3d = self.gx.esc == 2 && self.gx.fbh.len() == 512 * 384;
        let (fb, fbh) = (&self.gx.fb, &self.gx.fbh);
        if self.hd_a.len() == 512 * 384 {
            ampliar(&self.video.a, &mut self.hd_a, if hd3d { Some((fb, fbh)) } else { None });
        }
        if self.hd_b.len() == 512 * 384 {
            ampliar(&self.video.b, &mut self.hd_b, None);
        }
    }

    /// La interrupción de la cola de geometría es de nivel: mientras la cola esté «menos de media» o «vacía»
    /// (la nuestra siempre lo está) el bit vuelve a activarse tras reconocerlo.
    fn nivel_gx(&mut self, proc: usize) {
        if proc == 0 && self.io9[0x603] & 0xC0 != 0 {
            self.iff[0] |= 1 << IRQ_GEOMETRIA;
        }
    }

    pub fn io_escribir8(&mut self, proc: usize, a: u32, v: u8) {
        let off = (a & 0x1FFF) as usize;
        // Registros de un byte
        if proc == 0 && (0x240..=0x249).contains(&off) {
            if off == 0x247 {
                self.wramcnt = v & 3;
                self.remapear_mem();
            } else {
                let i = if off == 0x248 { 7 } else if off == 0x249 { 8 } else { off - 0x240 };
                self.vramcnt[i] = v;
                self.remapear_vram();
            }
            return;
        }
        if off == 0x300 {
            self.io(proc)[off] = v;
            if proc == 1 && off == 0x300 {
                return;
            }
            return;
        }
        if proc == 1 && off == 0x300 {
            return;
        }
        if (0x1A8..0x1B0).contains(&off) {
            self.cart_cmd[off - 0x1A8] = v;
            return;
        }
        if proc == 1 && a & 0x1FFF == 0x301 {
            if v >> 6 == 2 {
                self.halt7 = true;
            }
            return;
        }
        let actual = self.io_leer16(proc, a & !1);
        let nuevo = if a & 1 != 0 { (actual & 0x00FF) | (v as u16) << 8 } else { (actual & 0xFF00) | v as u16 };
        // El byte alto de IPCSYNC/IME y similares se resuelve igual que una escritura de 16 bits
        if off & !1 == 0x214 {
            let m = (v as u32) << ((a & 1) * 8);
            self.iff[proc] &= !m;
            self.nivel_gx(proc);
            return;
        }
        self.io_escribir16(proc, a & !1, nuevo);
    }

    pub fn io_escribir16(&mut self, proc: usize, a: u32, v: u16) {
        if let Some(t) = self.traza.as_mut() {
            *t.entry((proc, a & !1, true)).or_insert(0) += 1;
        }
        let off = (a & 0x1FFE) as usize;
        match off {
            0x004 => {
                // solo se guardan los bits de habilitación y el valor de comparación
                self.dispstat[proc] = (self.dispstat[proc] & 0x0047) | (v & 0xFFB8);
                return;
            }
            0x180 => {
                if crate::traza("TRAZA_IPC") {
                    eprintln!("IPC{} <- {:04x}", if proc == 0 { 9 } else { 7 }, v);
                }
                self.ipc_sync[proc] = (self.ipc_sync[proc] & 0x000F) | (v & 0x6F00);
                if v & 0x2000 != 0 && self.ipc_sync[1 - proc] & 0x4000 != 0 {
                    self.pedir_irq(1 - proc, IRQ_IPC_SYNC);
                }
                return;
            }
            0x184 => {
                self.fifo_control(proc, v);
                return;
            }
            0x208 => {
                self.ime[proc] = (v & 1) as u32;
                return;
            }
            0x210 => {
                self.ie[proc] = (self.ie[proc] & 0xFFFF_0000) | v as u32;
                return;
            }
            0x212 => {
                self.ie[proc] = (self.ie[proc] & 0x0000_FFFF) | (v as u32) << 16;
                return;
            }
            0x214 => {
                self.iff[proc] &= !(v as u32);
                self.nivel_gx(proc);
                return;
            }
            0x216 => {
                self.iff[proc] &= !((v as u32) << 16);
                self.nivel_gx(proc);
                return;
            }
            0x100 | 0x104 | 0x108 | 0x10C => {
                self.timers[proc][(off - 0x100) / 4].recarga = v;
                return;
            }
            0x102 | 0x106 | 0x10A | 0x10E => {
                let t = &mut self.timers[proc][(off - 0x102) / 4];
                let estaba = t.control & 0x80 != 0;
                t.control = v & 0xC7;
                if !estaba && v & 0x80 != 0 {
                    t.contador = t.recarga;
                    t.resto = 0;
                }
                return;
            }
            0x138 if proc == 1 => {
                self.rtc_escribir(v);
                return;
            }
            0x602 if proc == 0 => {
                self.io9[0x602] = v as u8;
                self.io9[0x603] = (v >> 8) as u8;
                // modo de la interrupción de la cola 3D (1 = menos de la mitad, 2 = vacía): siempre se cumple
                if v >> 14 != 0 {
                    self.pedir_irq(0, IRQ_GEOMETRIA);
                }
                return;
            }
            0x1A2 => {
                let cnt = crudo16(self.io(proc), 0x1A0);
                if cnt & 0x8000 != 0 {
                    let r = self.guardado.transferir(v as u8, cnt & 0x40 != 0);
                    if crate::traza("TRAZA_AUX") {
                        eprintln!("AUX{} cnt={:04x} <- {:02x} -> {:02x}", proc, cnt, v as u8, r);
                    }
                    self.aux_dato = r;
                }
                return;
            }
            0x1A0 => {
                self.io(proc)[off] = v as u8;
                self.io(proc)[off + 1] = (v >> 8) as u8;
                return;
            }
            0x1A4 => {
                self.rom_cnt = (self.rom_cnt & 0xFFFF_0000) | v as u32;
                return;
            }
            0x1A6 => {
                self.cart_escribir_cnt_alto(v);
                return;
            }
            0x1A8 | 0x1AA | 0x1AC | 0x1AE => {
                let i = off - 0x1A8;
                self.cart_cmd[i] = v as u8;
                self.cart_cmd[i + 1] = (v >> 8) as u8;
                return;
            }
            0x1C2 if proc == 1 => {
                self.spi_escribir(v);
                return;
            }
            0x280 | 0x290..=0x29E | 0x2B0 | 0x2B8..=0x2BE => {
                self.io(proc)[off] = v as u8;
                self.io(proc)[off + 1] = (v >> 8) as u8;
                if proc == 0 {
                    self.recalcular_matematica();
                }
                return;
            }
            0x304 if proc == 0 => {
                self.powcnt1 = v;
                return;
            }
            _ => {}
        }
        // Registros de DMA
        if (0x0B0..0x0E0).contains(&off) {
            if false {
                self.parar = true;
            }
            if crate::traza("TRAZA_DMA") {
                eprintln!("DMA{} reg {:03x} <- {:04x}", proc, off, v);
            }
            let n = (off - 0x0B0) / 12;
            let campo = (off - 0x0B0) % 12;
            let d = &mut self.dma[proc][n];
            match campo {
                0 => d.origen = (d.origen & 0xFFFF_0000) | v as u32,
                2 => d.origen = (d.origen & 0x0000_FFFF) | (v as u32) << 16,
                4 => d.destino = (d.destino & 0xFFFF_0000) | v as u32,
                6 => d.destino = (d.destino & 0x0000_FFFF) | (v as u32) << 16,
                8 => d.cuenta = v as u32,
                _ => {
                    let estaba = d.control & 0x8000 != 0;
                    d.control = v;
                    if !estaba && v & 0x8000 != 0 {
                        d.origen_int = d.origen & 0x0FFF_FFFF;
                        d.destino_int = d.destino & 0x0FFF_FFFF;
                        let max = if proc == 0 { 0x20_0000 } else if n == 3 { 0x1_0000 } else { 0x4000 };
                        let c = d.cuenta & (max - 1);
                        d.cuenta_int = if c == 0 { max } else { c };
                        let timing = if proc == 0 { (v >> 11) & 7 } else { (v >> 12) & 3 };
                        if timing == 0 || (proc == 0 && timing == 7) {
                            // inicio 7 en ARM9 = cola de geometría; sin motor 3D siempre está lista
                            self.dma_ejecutar(proc, n);
                        } else if (proc == 0 && timing == 5) || (proc == 1 && timing == 2) {
                            self.dma_cartucho();
                        }
                    }
                }
            }
            let v = if campo >= 10 { self.dma[proc][n].control } else { v };
            let io = self.io(proc);
            io[off] = v as u8;
            io[off + 1] = (v >> 8) as u8;
            return;
        }
        let io = self.io(proc);
        io[off] = v as u8;
        io[off + 1] = (v >> 8) as u8;
    }

    // ------------------------------------------------------------------ FIFO entre procesadores
    fn fifo_estado(&self, proc: usize) -> u16 {
        let envio = &self.fifo[proc];
        let recibo = &self.fifo[1 - proc];
        let mut v = self.fifo_cnt[proc] & 0xC404; // habilitar, error, irq de recibo, irq de envío vacío (bits 15,14,10,2)
        v &= !0x0003;
        if envio.is_empty() {
            v |= 1;
        }
        if envio.len() >= 16 {
            v |= 2;
        }
        if recibo.is_empty() {
            v |= 0x0100;
        }
        if recibo.len() >= 16 {
            v |= 0x0200;
        }
        v | (self.fifo_cnt[proc] & 0x0008 & 0)
    }
    fn fifo_control(&mut self, proc: usize, v: u16) {
        let antes = self.fifo_cnt[proc];
        if v & 0x0008 != 0 {
            self.fifo[proc].clear();
        }
        if v & 0x4000 != 0 {
            self.fifo_cnt[proc] &= !0x4000; // se borra el bit de error
        }
        let nuevo = (v & 0x8404) | (self.fifo_cnt[proc] & 0x4000);
        self.fifo_cnt[proc] = nuevo;
        // IRQ por enviar vacío si se activa con la cola ya vacía
        if nuevo & 4 != 0 && antes & 4 == 0 && self.fifo[proc].is_empty() {
            self.pedir_irq(proc, IRQ_IPC_ENVIO_VACIO);
        }
        // IRQ por recibo no vacío
        if nuevo & 0x0400 != 0 && antes & 0x0400 == 0 && !self.fifo[1 - proc].is_empty() {
            self.pedir_irq(proc, IRQ_IPC_RECIBO);
        }
        if v & 0x0008 != 0 && self.fifo_cnt[1 - proc] & 0x0400 != 0 {
            // vaciar la cola no genera interrupciones adicionales
        }
    }
    fn fifo_enviar(&mut self, proc: usize, v: u32) {
        if crate::traza("TRAZA_FIFO") {
            eprintln!("FIFO{} envia {:08x} (cola {})", if proc == 0 { 9 } else { 7 }, v, self.fifo[proc].len());
        }
        if self.fifo_cnt[proc] & 0x8000 == 0 {
            return;
        }
        if self.fifo[proc].len() >= 16 {
            self.fifo_cnt[proc] |= 0x4000;
            return;
        }
        let estaba_vacia = self.fifo[proc].is_empty();
        self.fifo[proc].push_back(v);
        if estaba_vacia && self.fifo_cnt[1 - proc] & 0x0400 != 0 {
            self.pedir_irq(1 - proc, IRQ_IPC_RECIBO);
        }
    }
    fn fifo_recibir(&mut self, proc: usize) -> u32 {
        let otro = 1 - proc;
        if self.fifo_cnt[proc] & 0x8000 == 0 {
            return self.fifo_ultimo[proc];
        }
        match self.fifo[otro].pop_front() {
            Some(v) => {
                if crate::traza("TRAZA_FIFO") { eprintln!("FIFO{} recibe {:08x}", if proc == 0 { 9 } else { 7 }, v); }
                self.fifo_ultimo[proc] = v;
                if self.fifo[otro].is_empty() && self.fifo_cnt[otro] & 4 != 0 {
                    self.pedir_irq(otro, IRQ_IPC_ENVIO_VACIO);
                }
                v
            }
            None => {
                self.fifo_cnt[proc] |= 0x4000;
                self.fifo_ultimo[proc]
            }
        }
    }

    // ------------------------------------------------------------------ división y raíz cuadrada
    fn recalcular_matematica(&mut self) {
        let cnt = crudo16(&self.io9, 0x280);
        let num = crudo32(&self.io9, 0x290) as u64 | (crudo32(&self.io9, 0x294) as u64) << 32;
        let den = crudo32(&self.io9, 0x298) as u64 | (crudo32(&self.io9, 0x29C) as u64) << 32;
        let (res, rem, cero) = match cnt & 3 {
            0 => {
                let (n, d) = (num as i32, den as i32);
                if d == 0 {
                    ((if n < 0 { 1i64 } else { -1i64 }) as u64, n as i64 as u64, true)
                } else if n == i32::MIN && d == -1 {
                    ((i32::MIN as i64).wrapping_neg() as u64, 0, false)
                } else {
                    ((n / d) as i64 as u64, (n % d) as i64 as u64, false)
                }
            }
            1 => {
                let (n, d) = (num as i64, den as i32 as i64);
                if d == 0 {
                    ((if n < 0 { 1i64 } else { -1i64 }) as u64, n as u64, true)
                } else {
                    (n.wrapping_div(d) as u64, n.wrapping_rem(d) as u64, false)
                }
            }
            _ => {
                let (n, d) = (num as i64, den as i64);
                if d == 0 {
                    ((if n < 0 { 1i64 } else { -1i64 }) as u64, n as u64, true)
                } else {
                    (n.wrapping_div(d) as u64, n.wrapping_rem(d) as u64, false)
                }
            }
        };
        self.div_res = res;
        self.div_rem = rem;
        self.div_cnt = (cnt & 3) | if cero { 0x4000 } else { 0 };
        for (i, b) in res.to_le_bytes().iter().enumerate() {
            self.io9[0x2A0 + i] = *b;
        }
        for (i, b) in rem.to_le_bytes().iter().enumerate() {
            self.io9[0x2A8 + i] = *b;
        }
        // raíz cuadrada
        let scnt = crudo16(&self.io9, 0x2B0);
        let param = crudo32(&self.io9, 0x2B8) as u64 | (crudo32(&self.io9, 0x2BC) as u64) << 32;
        let valor = if scnt & 1 != 0 { param } else { param & 0xFFFF_FFFF };
        let mut r = (valor as f64).sqrt() as u64;
        while r * r > valor {
            r -= 1;
        }
        while (r + 1) * (r + 1) <= valor {
            r += 1;
        }
        self.sqrt_res = r as u32;
        self.sqrt_cnt = scnt & 1;
        for (i, b) in (r as u32).to_le_bytes().iter().enumerate() {
            self.io9[0x2B4 + i] = *b;
        }
    }

    // ------------------------------------------------------------------ DMA
    pub fn dma_ejecutar(&mut self, proc: usize, n: usize) {
        let d = self.dma[proc][n];
        let ancho32 = d.control & 0x0400 != 0;
        let paso_origen: i32 = match (d.control >> 7) & 3 {
            0 => 1,
            1 => -1,
            _ => 0,
        };
        let paso_destino: i32 = match (d.control >> 5) & 3 {
            0 | 3 => 1,
            1 => -1,
            _ => 0,
        };
        let tam = if ancho32 { 4 } else { 2 };
        let mut o = d.origen_int;
        let mut dest = d.destino_int;
        let dest0 = d.destino_int;
        // camino rápido: palabras de 32 bits hacia la cola de comandos 3D
        let a_cola = proc == 0 && ancho32 && (dest0 & !0x3F) == 0x0400_0400 && paso_destino == 0;
        for _ in 0..d.cuenta_int {
            if a_cola {
                let v = Bus9(self).leer32(o);
                self.escr = self.escr.wrapping_add(1);
                self.gx.escribir_fifo(v);
                self.gx_revisar();
            } else if proc == 0 {
                let mut b = Bus9(self);
                if ancho32 {
                    let v = b.leer32(o);
                    b.escribir32(dest, v);
                } else {
                    let v = b.leer16(o);
                    b.escribir16(dest, v);
                }
            } else {
                let mut b = Bus7(self);
                if ancho32 {
                    let v = b.leer32(o);
                    b.escribir32(dest, v);
                } else {
                    let v = b.leer16(o);
                    b.escribir16(dest, v);
                }
            }
            o = (o as i32).wrapping_add(paso_origen * tam) as u32;
            dest = (dest as i32).wrapping_add(paso_destino * tam) as u32;
        }
        // al terminar una transferencia a la cola 3D, la cola queda vacía: se avisa si el juego pidió la interrupción
        if proc == 0 && (0x0400_0400..0x0400_0600).contains(&dest0) && self.io9[0x603] & 0xC0 != 0 {
            self.pedir_irq(0, IRQ_GEOMETRIA);
        }
        let timing = if proc == 0 { (d.control >> 11) & 7 } else { (d.control >> 12) & 3 };
        let dm = &mut self.dma[proc][n];
        dm.origen_int = o;
        dm.destino_int = dest;
        if d.control & 0x4000 != 0 {
            self.iff[proc] |= 1 << (IRQ_DMA0 + n as u32);
        }
        let dm = &mut self.dma[proc][n];
        if d.control & 0x0200 != 0 && timing != 0 {
            // repetir: se recarga la cuenta (y el destino si corresponde) y sigue habilitado
            let max = if proc == 0 { 0x20_0000 } else if n == 3 { 0x1_0000 } else { 0x4000 };
            let c = dm.cuenta & (max - 1);
            dm.cuenta_int = if c == 0 { max } else { c };
            if (d.control >> 5) & 3 == 3 {
                dm.destino_int = dm.destino & 0x0FFF_FFFF;
            }
        } else {
            dm.control &= !0x8000;
            let off = 0x0B0 + n * 12 + 10;
            let c = dm.control;
            let io = if proc == 0 { &mut self.io9 } else { &mut self.io7 };
            io[off] = c as u8;
            io[off + 1] = (c >> 8) as u8;
        }
    }

    /// DMA sincronizado con la ranura del cartucho: reparte las palabras que ya están listas.
    pub fn dma_cartucho(&mut self) {
        let mut guardia = 0;
        while !self.cart_buf.is_empty() && guardia < 4096 {
            guardia += 1;
            let mut hecho = false;
            for proc in 0..2 {
                for n in 0..4 {
                    let c = self.dma[proc][n].control;
                    if c & 0x8000 == 0 {
                        continue;
                    }
                    let timing = if proc == 0 { (c >> 11) & 7 } else { (c >> 12) & 3 };
                    let es_cart = if proc == 0 { timing == 5 } else { timing == 2 };
                    if es_cart {
                        if crate::traza("TRAZA_DMA") {
                            let d = self.dma[proc][n];
                            eprintln!("DMA cart ch{} dst={:08x} cnt={} ctl={:04x} buf={}", n, d.destino_int, d.cuenta_int, d.control, self.cart_buf.len());
                        }
                        self.dma_ejecutar(proc, n);
                        hecho = true;
                    }
                }
            }
            if !hecho {
                break;
            }
        }
    }

    /// Dispara los DMA que esperan un evento (`evento`: 1 = VBlank, 2 = HBlank en ARM9).
    pub fn dma_evento(&mut self, evento: u16, proc_hblank: bool) {
        for proc in 0..2 {
            for n in 0..4 {
                let c = self.dma[proc][n].control;
                if c & 0x8000 == 0 {
                    continue;
                }
                let timing = if proc == 0 { (c >> 11) & 7 } else { (c >> 12) & 3 };
                if timing == evento && (evento == 1 || (proc == 0 && proc_hblank)) {
                    self.dma_ejecutar(proc, n);
                }
            }
        }
    }

    // ------------------------------------------------------------------ temporizadores
    pub fn avanzar_timers(&mut self, ciclos: u32) {
        for proc in 0..2 {
            let mut desborde_anterior = false;
            for i in 0..4 {
                let c = self.timers[proc][i].control;
                if c & 0x80 == 0 {
                    desborde_anterior = false;
                    continue;
                }
                let mut ticks = 0u32;
                if c & 4 != 0 && i > 0 {
                    if desborde_anterior {
                        ticks = 1;
                    }
                } else {
                    let div = match c & 3 {
                        0 => 1,
                        1 => 64,
                        2 => 256,
                        _ => 1024,
                    };
                    let t = &mut self.timers[proc][i];
                    t.resto += ciclos;
                    ticks = t.resto / div;
                    t.resto %= div;
                }
                desborde_anterior = false;
                if ticks == 0 {
                    continue;
                }
                let t = &mut self.timers[proc][i];
                let mut total = t.contador as u32 + ticks;
                let mut desbordes = 0;
                while total > 0xFFFF {
                    desbordes += 1;
                    total = total - 0x10000 + t.recarga as u32;
                    if t.recarga == 0xFFFF && total > 0xFFFF {
                        break;
                    }
                }
                t.contador = total as u16;
                if desbordes > 0 {
                    desborde_anterior = true;
                    if t.control & 0x40 != 0 {
                        self.iff[proc] |= 1 << (IRQ_TIMER0 + i as u32);
                    }
                }
            }
        }
    }
}

/// Amplía una pantalla de 256×192 a 512×384 con EPX (suaviza las diagonales del arte de píxeles sin difuminar).
/// `tresd` = (3D nativo, 3D en alta definición): donde la imagen coincide con el 3D nativo se usa el de alta definición.
fn ampliar(src: &[u32], dst: &mut [u32], tresd: Option<(&[u32], &[u32])>) {
    let (an, al, w) = (256usize, 192usize, 512usize);
    for y in 0..al {
        let (ya, yd) = (y.saturating_sub(1), (y + 1).min(al - 1));
        for x in 0..an {
            let c = src[y * an + x];
            let (xl, xr) = (x.saturating_sub(1), (x + 1).min(an - 1));
            let es3d = match tresd {
                Some((fb, _)) => fb[y * an + x] != 0 && fb[y * an + x] == c,
                None => false,
            };
            let o = y * 2 * w + x * 2;
            if es3d {
                let (fb, h) = tresd.unwrap();
                for k in 0..4 {
                    let p = o + (k >> 1) * w + (k & 1);
                    dst[p] = if h[p] != 0 {
                        h[p]
                    } else {
                        // Contorno del modelo: este subpíxel no lo cubre el 3D, así que asoma lo que hay detrás,
                        // tomado del vecino de ese lado que no tiene 3D.
                        let nx = y * an + if k & 1 == 0 { xl } else { xr };
                        let ny = if k >> 1 == 0 { ya } else { yd } * an + x;
                        if fb[nx] == 0 { src[nx] } else if fb[ny] == 0 { src[ny] } else { c }
                    };
                }
                continue;
            }
            let a = src[ya * an + x];
            let d = src[yd * an + x];
            let l = src[y * an + xl];
            let r = src[y * an + xr];
            let (mut q1, mut q2, mut q3, mut q4) = (c, c, c, c);
            if l == a && l != d && a != r { q1 = a; }
            if a == r && a != l && r != d { q2 = r; }
            if d == l && d != r && l != a { q3 = l; }
            if r == d && r != a && d != l { q4 = d; }
            dst[o] = q1;
            dst[o + 1] = q2;
            dst[o + w] = q3;
            dst[o + w + 1] = q4;
            // Contorno por fuera: el píxel nativo quedó sin 3D, pero en alta definición el modelo de al lado
            // alcanza a cubrir parte de él.
            if let Some((fb, h)) = tresd {
                let i = y * an + x;
                let junto = |n: usize| fb[n] != 0 && fb[n] == src[n];
                if fb[i] == 0 && (junto(y * an + xl) || junto(y * an + xr) || junto(ya * an + x) || junto(yd * an + x)) {
                    for k in 1..4 {
                        let p = o + (k >> 1) * w + (k & 1);
                        if h[p] != 0 {
                            dst[p] = h[p];
                        }
                    }
                }
            }
        }
    }
}
