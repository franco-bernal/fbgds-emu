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
        self.cart_cuenta += 1;
        if cmd[0] == 0xB7 {
            self.cart_log.push((cmd[1] as u32) << 24 | (cmd[2] as u32) << 16 | (cmd[3] as u32) << 8 | cmd[4] as u32);
        }
        if crate::traza("TRAZA_CART") {
            eprintln!("CART cmd={:02x?} tam={} cnt={:08x}", cmd, tam, self.rom_cnt);
        }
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
            self.dma_cartucho();
        }
    }

    fn cart_terminar(&mut self) {
        self.rom_cnt &= !(0x8000_0000 | 0x0080_0000);
        // La interrupción de «transferencia terminada» se habilita con el bit 14 de AUXSPICNT (0x040001A0) del
        // procesador dueño de la ranura (EXMEMCNT bit 11); el bit 30 de ROMCTRL es el sentido de los datos.
        let proc = if crate::sistema::leer_io16(&self.io9, 0x204) & 0x0800 != 0 { 1 } else { 0 };
        let auxspicnt = crate::sistema::leer_io16(if proc == 0 { &self.io9 } else { &self.io7 }, 0x1A0);
        if auxspicnt & 0x4000 != 0 {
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
        if crate::traza("TRAZA_SPI") {
            eprintln!("SPI cnt={:04x} dato={:02x}", cnt, v & 0xFF);
        }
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
            if dispositivo == 1 && self.spi_estado == 3 {
                self.flash_wel = false; // la página queda escrita y la escritura se deshabilita sola
            }
            self.spi_estado = 0;
            self.spi_cuenta = 0;
        }
    }

    fn spi_firmware(&mut self, entrada: u8) -> u8 {
        // Memoria flash del firmware (256 KB): lectura, escritura de página y registro de estado.
        if self.flash.is_empty() {
            self.flash = crate::boot::flash_inicial();
        }
        match self.spi_estado {
            0 => {
                self.spi_cuenta = 0;
                self.spi_dir = 0;
                self.spi_estado = match entrada {
                    0x03 | 0x0B | 0x0A | 0x02 | 0xDB | 0xD8 | 0x20 => {
                        self.spi_cmd = entrada;
                        1
                    }
                    0x05 => 4,
                    0x06 => {
                        self.flash_wel = true;
                        9
                    }
                    0x04 => {
                        self.flash_wel = false;
                        9
                    }
                    0x9F => 5,
                    _ => 9,
                };
                0
            }
            1 => {
                self.spi_dir = self.spi_dir << 8 | entrada as u32;
                self.spi_cuenta += 1;
                if self.spi_cuenta == 3 {
                    self.spi_dir &= 0x3FFFF;
                    match self.spi_cmd {
                        0x03 => self.spi_estado = 2,
                        0x0B => self.spi_estado = 6, // un byte falso antes de los datos
                        0x0A | 0x02 => {
                            if self.flash_wel {
                                // 0x0A = borrar y escribir la página; 0x02 = solo escribir
                                if self.spi_cmd == 0x0A {
                                    let base = (self.spi_dir & !0xFF) as usize;
                                    for i in 0..256 {
                                        self.flash[base + i] = 0xFF;
                                    }
                                }
                            }
                            self.spi_estado = 3;
                        }
                        _ => {
                            // borrado de sector/página: se aplica de inmediato
                            if self.flash_wel {
                                let (base, largo) = match self.spi_cmd {
                                    0xD8 => ((self.spi_dir & !0xFFFF) as usize, 0x10000),
                                    0xDB => ((self.spi_dir & !0xFF) as usize, 0x100),
                                    _ => ((self.spi_dir & !0xFF) as usize, 0x100),
                                };
                                for i in 0..largo {
                                    if base + i < self.flash.len() {
                                        self.flash[base + i] = 0xFF;
                                    }
                                }
                                self.flash_wel = false;
                            }
                            self.spi_estado = 9;
                        }
                    }
                }
                0
            }
            2 => {
                let b = self.flash[(self.spi_dir & 0x3FFFF) as usize];
                self.spi_dir += 1;
                b
            }
            6 => {
                self.spi_estado = 2;
                0
            }
            3 => {
                if self.flash_wel {
                    let a = (self.spi_dir & 0x3FFFF) as usize;
                    let pagina = a & !0xFF;
                    let off = a & 0xFF;
                    self.flash[pagina + off] &= entrada;
                    self.spi_dir = (pagina + ((off + 1) & 0xFF)) as u32;
                }
                0
            }
            4 => {
                // estado: bit 1 = escritura habilitada; la escritura termina al instante (bit 0 = 0)
                (self.flash_wel as u8) << 1
            }
            5 => {
                let i = self.spi_cuenta as usize;
                self.spi_cuenta += 1;
                [0x20u8, 0x40, 0x12].get(i).copied().unwrap_or(0)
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
