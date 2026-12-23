//! Memoria de guardado del cartucho (AUXSPI): EEPROM de 8 o 64 KB, o flash de 256 o 512 KB, según el juego.

/// Códigos de juego con flash de 512 KB (Pokémon Diamante, Perla, Platino, Oro HeartGold, Plata SoulSilver, Negro/Blanco y 2).
const CON_FLASH_512K: [&[u8]; 9] = [b"ADA", b"APA", b"CPU", b"IPK", b"IPG", b"IRB", b"IRA", b"IRE", b"IRD"];

const EEPROM_GRANDE: usize = 0x1_0000;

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
    /// Mario Kart DS usa flash de 256 KB; para los demás se supone una EEPROM de 8 KB, que crece a 64 KB si el juego la necesita.
    pub fn para_juego(codigo: &[u8]) -> Self {
        let mut f = Self::nuevo();
        if CON_FLASH_512K.iter().any(|c| codigo.starts_with(c)) {
            f.datos = vec![0xFF; 0x8_0000];
        } else if !codigo.starts_with(b"AMC") {
            f.datos = vec![0xFF; 0x2000];
            f.nd = 2;
            f.eeprom = true;
        }
        f
    }

    /// La EEPROM de 64 KB habla igual que la de 8 KB: se distinguen porque el juego pide direcciones más altas.
    pub fn ampliar_eeprom(&mut self) {
        if self.eeprom && self.datos.len() < EEPROM_GRANDE {
            self.datos.resize(EEPROM_GRANDE, 0xFF);
        }
    }

    /// Procesa un byte del bus. `mantener`: el chip sigue seleccionado tras este byte.
    pub fn transferir(&mut self, b: u8, mantener: bool) -> u8 {
        let mut mask = self.datos.len() as u32 - 1;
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
                0x9F => {
                    // identificador del chip: 2 Mbit (256 KB) = 0x12, 4 Mbit (512 KB) = 0x13
                    let capacidad = if self.datos.len() >= 0x8_0000 { 0x13 } else { 0x12 };
                    sal = [0x20, 0x40, capacidad][((self.paso - 1) as usize).min(2)]
                }
                0x05 => sal = (self.wel as u8) << 1,
                0x03 | 0x0B | 0x02 | 0x0A | 0xDB | 0xD8 | 0xD7 => {
                    if self.paso <= self.nd {
                        self.dir = (self.dir << 8) | b as u32;
                        if self.paso == self.nd {
                            if self.dir > mask {
                                self.ampliar_eeprom();
                                mask = self.datos.len() as u32 - 1;
                            }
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
                                // al llegar al final de la página se vuelve a su comienzo
                                let pagina = if !self.eeprom { 0xFF } else if self.datos.len() < EEPROM_GRANDE { 0x1F } else { 0x7F };
                                self.dir = (self.dir & !pagina) | ((self.dir + 1) & pagina);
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

#[cfg(test)]
mod pruebas {
    use super::*;

    fn orden(f: &mut Flash, bytes: &[u8]) -> Vec<u8> {
        let mut r = Vec::new();
        for (i, &b) in bytes.iter().enumerate() {
            r.push(f.transferir(b, i + 1 < bytes.len()));
        }
        r
    }

    #[test]
    fn pokemon_usa_flash_de_512k_y_conserva_lo_escrito() {
        let mut f = Flash::para_juego(b"ADAS");
        assert_eq!(f.datos.len(), 0x8_0000);
        assert_eq!(orden(&mut f, &[0x9F, 0, 0, 0]), vec![0, 0x20, 0x40, 0x13]);
        orden(&mut f, &[0x06]);
        orden(&mut f, &[0x0A, 0x07, 0xFF, 0x00, 0x11, 0x22, 0x33]);
        let r = orden(&mut f, &[0x03, 0x07, 0xFF, 0x00, 0, 0, 0]);
        assert_eq!(&r[4..], &[0x11, 0x22, 0x33]);
        assert!(f.sucio);
    }

    #[test]
    fn la_eeprom_crece_a_64k_si_el_juego_pide_direcciones_altas() {
        let mut f = Flash::para_juego(b"AB3P");
        orden(&mut f, &[0x06]);
        orden(&mut f, &[0x02, 0x00, 0x00, 0x11]);
        assert_eq!(f.datos.len(), 0x2000);
        orden(&mut f, &[0x06]);
        // escribe en la segunda copia, cruzando el final de una página de 128 bytes
        orden(&mut f, &[0x02, 0x80, 0x7F, 0x22, 0x33]);
        assert_eq!(f.datos.len(), 0x1_0000);
        assert_eq!((f.datos[0], f.datos[0x807F], f.datos[0x8000]), (0x11, 0x22, 0x33));
    }

    #[test]
    fn otros_juegos_siguen_con_eeprom_de_8k_y_mario_kart_con_256k() {
        assert_eq!(Flash::para_juego(b"A2DP").datos.len(), 0x2000);
        assert_eq!(Flash::para_juego(b"AMCP").datos.len(), 0x4_0000);
    }
}

crate::campos!(Flash { datos, cmd, paso, dir, wel, sucio, nd, eeprom });
