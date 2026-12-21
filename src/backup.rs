//! Memoria de guardado del cartucho (AUXSPI): flash serie de 256 KB.

pub struct Flash {
    pub datos: Vec<u8>,
    cmd: u8,
    paso: u32,
    dir: u32,
    wel: bool,
    pub sucio: bool,
    /// bytes de dirección (2 = EEPROM, 3 = flash)
    nd: u32,
    eeprom: bool,
}

impl Flash {
    pub fn nuevo() -> Self {
        Flash { datos: vec![0xFF; 0x4_0000], cmd: 0, paso: 0, dir: 0, wel: false, sucio: false, nd: 3, eeprom: false }
    }

    /// Elige el tipo de chip según el código del juego (cabecera, 4 letras).
    /// Mario Kart DS usa flash de 256 KB; para los demás se supone una EEPROM de 64 Kbit (8 KB).
    pub fn para_juego(codigo: &[u8]) -> Self {
        let mut f = Self::nuevo();
        if !codigo.starts_with(b"AMC") {
            f.datos = vec![0xFF; 0x2000];
            f.nd = 2;
            f.eeprom = true;
        }
        f
    }

    /// Procesa un byte del bus. `mantener`: el chip sigue seleccionado tras este byte.
    pub fn transferir(&mut self, b: u8, mantener: bool) -> u8 {
        let mask = self.datos.len() as u32 - 1;
        let mut sal = 0u8;
        if self.paso == 0 {
            self.cmd = b;
            match b {
                0x06 => self.wel = true,
                0x04 => self.wel = false,
                _ => {}
            }
        } else {
            match self.cmd {
                0x9F => sal = [0x20, 0x40, 0x12][((self.paso - 1) as usize).min(2)],
                0x05 => sal = (self.wel as u8) << 1,
                0x03 | 0x0B | 0x02 | 0x0A | 0xDB | 0xD8 | 0xD7 => {
                    if self.paso <= self.nd {
                        self.dir = (self.dir << 8) | b as u32;
                        if self.paso == self.nd {
                            self.dir &= mask;
                            match self.cmd {
                                0xDB if self.wel => self.borrar(self.dir & !0xFF, 0x100),
                                0xD8 if self.wel => self.borrar(self.dir & !0xFFFF, 0x1_0000),
                                0xD7 if self.wel => self.borrar(self.dir & !0xFFF, 0x1000),
                                _ => {}
                            }
                        }
                    } else {
                        match self.cmd {
                            0x03 | 0x0B => {
                                sal = self.datos[self.dir as usize];
                                self.dir = (self.dir + 1) & mask;
                            }
                            0x02 if self.wel => {
                                if self.eeprom { self.datos[self.dir as usize] = b; } else { self.datos[self.dir as usize] &= b; }
                                self.sucio = true;
                                self.dir = if self.eeprom { (self.dir & !0x1F) | ((self.dir + 1) & 0x1F) } else { (self.dir & !0xFF) | ((self.dir + 1) & 0xFF) };
                            }
                            0x0A if self.wel => {
                                if self.paso == self.nd + 1 {
                                    self.borrar(self.dir & !0xFF, 0x100);
                                }
                                self.datos[self.dir as usize] = b;
                                self.sucio = true;
                                self.dir = (self.dir & !0xFF) | ((self.dir + 1) & 0xFF);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        self.paso += 1;
        if !mantener {
            if matches!(self.cmd, 0x02 | 0x0A | 0xDB | 0xD8 | 0xD7) {
                self.wel = false;
            }
            self.paso = 0;
            self.dir = 0;
        }
        sal
    }

    fn borrar(&mut self, desde: u32, n: u32) {
        let m = self.datos.len() - 1;
        for i in 0..n {
            self.datos[((desde + i) as usize) & m] = 0xFF;
        }
        self.sucio = true;
    }
}
