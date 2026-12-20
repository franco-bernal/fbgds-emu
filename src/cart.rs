//! Ranura del cartucho (comandos sin cifrar) y bus SPI (pantalla táctil, firmware, energía).

use crate::io::IRQ_CART;
use crate::sistema::Sistema;

impl Sistema {
    /// Escribe el byte alto de ROMCTRL; si trae el bit de inicio arranca una transferencia.
    pub fn cart_escribir_cnt_alto(&mut self, v: u16) {
        let antes = self.rom_cnt;
        // bit 31 (inicio) y 23 (dato listo) los manejamos nosotros
        self.rom_cnt = (self.rom_cnt & 0x0000_FFFF) | (v as u32) << 16;
        self.rom_cnt = (self.rom_cnt & !0x0080_0000) | (antes & 0x0080_0000);
        if v & 0x8000 != 0 && antes & 0x8000_0000 == 0 && self.rom_cnt & 0x8000_0000 != 0 {
            self.cart_iniciar();
        } else if antes & 0x8000_0000 != 0 {
            self.rom_cnt |= 0x8000_0000;
        }
    }

    fn cart_iniciar(&mut self) {
        let tam = match (self.rom_cnt >> 24) & 7 {
            0 => 0,
            7 => 4,
            n => 0x100usize << n,
        };
        let cmd = self.cart_cmd;
        self.cart_buf.clear();
        let mut bytes = vec![0xFFu8; tam];
        match cmd[0] {
            0x00 => {
                // cabecera: 0x1000 bytes repetidos
                for (i, b) in bytes.iter_mut().enumerate() {
                    *b = self.rom.get(i & 0xFFF).copied().unwrap_or(0xFF);
                }
            }
            0x90 | 0xB8 => {
                for (i, b) in bytes.iter_mut().enumerate() {
                    *b = [0xC2, 0x0F, 0x00, 0x00][i & 3];
                }
            }
            0xB7 => {
                let dir = (cmd[1] as u32) << 24 | (cmd[2] as u32) << 16 | (cmd[3] as u32) << 8 | cmd[4] as u32;
                let base = (dir & !0xFFF) as usize;
                let mut o = (dir & 0xFFF) as usize;
                for b in bytes.iter_mut() {
                    *b = self.rom.get(base + o).copied().unwrap_or(0xFF);
                    o = (o + 1) & 0xFFF;
                }
            }
            _ => {}
        }
        for c in bytes.chunks(4) {
            let mut w = [0xFFu8; 4];
            w[..c.len()].copy_from_slice(c);
            self.cart_buf.push_back(u32::from_le_bytes(w));
        }
        if self.cart_buf.is_empty() {
            self.cart_terminar();
        } else {
            self.rom_cnt |= 0x0080_0000;
        }
    }

    fn cart_terminar(&mut self) {
        self.rom_cnt &= !(0x8000_0000 | 0x0080_0000);
        if self.rom_cnt & 0x4000_0000 != 0 {
            let proc = if crate::sistema::leer_io16(&self.io9, 0x204) & 0x0800 != 0 { 1 } else { 0 };
            self.pedir_irq(proc, IRQ_CART);
        }
    }

    pub fn cart_leer_dato(&mut self) -> u32 {
        let v = self.cart_buf.pop_front().unwrap_or(0xFFFF_FFFF);
        if self.cart_buf.is_empty() && self.rom_cnt & 0x8000_0000 != 0 {
            self.cart_terminar();
        }
        v
    }

    // ------------------------------------------------------------------ SPI (ARM7)
    pub fn spi_leer(&mut self) -> u16 {
        self.spi_salida as u16
    }

    pub fn spi_escribir(&mut self, v: u16) {
        let cnt = crate::sistema::leer_io16(&self.io7, 0x1C0);
        if cnt & 0x8000 == 0 {
            return;
        }
        let dispositivo = (cnt >> 8) & 3;
        let mantener = cnt & 0x0800 != 0;
        let entrada = (v & 0xFF) as u8;
        let salida = match dispositivo {
            0 => 0, // administración de energía
            1 => self.spi_firmware(entrada),
            2 => self.spi_tactil(entrada),
            _ => 0,
        };
        self.spi_salida = salida;
        if !mantener {
            self.spi_estado = 0;
            self.spi_cuenta = 0;
        }
    }

    fn spi_firmware(&mut self, entrada: u8) -> u8 {
        // Lectura (0x03) de la memoria flash: se entrega solo la zona de ajustes de usuario.
        match self.spi_estado {
            0 => {
                self.spi_estado = if entrada == 0x03 { 1 } else { 9 };
                self.spi_cuenta = 0;
                self.spi_dir = 0;
                0
            }
            1 => {
                self.spi_dir = self.spi_dir << 8 | entrada as u32;
                self.spi_cuenta += 1;
                if self.spi_cuenta == 3 {
                    self.spi_estado = 2;
                }
                0
            }
            2 => {
                let b = crate::boot::firmware_byte(self.spi_dir);
                self.spi_dir += 1;
                b
            }
            _ => 0,
        }
    }

    fn spi_tactil(&mut self, entrada: u8) -> u8 {
        if entrada & 0x80 != 0 {
            // byte de control: canal en los bits 4-6
            let canal = (entrada >> 4) & 7;
            let valor: u16 = match (canal, self.tactil) {
                (1, Some((_, y))) => (y as u16 * 16).min(0xFFF),
                (5, Some((x, _))) => (x as u16 * 16).min(0xFFF),
                (1, None) | (5, None) => 0,
                (3 | 4, Some(_)) => 0x700,
                (_, _) => 0,
            };
            self.spi_valor = if canal == 1 || canal == 5 { valor } else { valor };
            self.spi_estado = 20;
            return 0;
        }
        match self.spi_estado {
            20 => {
                self.spi_estado = 21;
                ((self.spi_valor >> 5) & 0x7F) as u8
            }
            21 => {
                self.spi_estado = 20;
                ((self.spi_valor << 3) & 0xFF) as u8
            }
            _ => 0,
        }
    }
}
