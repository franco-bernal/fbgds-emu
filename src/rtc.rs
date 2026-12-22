//! Reloj de tiempo real (puerto serie en 0x04000138, solo ARM7).

use crate::sistema::Sistema;

#[derive(Default)]
pub struct Rtc {
    pub puerto: u16,
    cs: bool,
    clk: bool,
    bits: u8,        // bits ya recibidos del byte actual
    acum: u8,        // byte en construcción (primer bit recibido en el bit 0)
    pos: usize,      // número de byte dentro de la transacción
    reg: u8,
    lectura: bool,
    salida: [u8; 8], // bytes a entregar en una lectura
    n_salida: usize,
    bit_salida: u8,
    out_bit: u8,
    status1: u8,
    status2: u8,
    /// Fecha y hora que se entrega: año (2 dígitos), mes, día, día de la semana (0 = domingo), hora, minutos, segundos.
    pub fecha: Option<[u32; 7]>,
}

fn bcd(v: u32) -> u8 {
    (((v / 10) << 4) | (v % 10)) as u8
}

fn invertir(b: u8) -> u8 {
    b.reverse_bits()
}

impl Rtc {
    fn preparar_lectura(&mut self) {
        // Si la página no la fija: sábado 20 de diciembre de 2025, 12:00:00.
        let [a, m, d, dow, h, mi, s] = self.fecha.unwrap_or([25, 12, 20, 6, 12, 0, 0]);
        self.n_salida = 0;
        match self.reg {
            0 => {
                self.salida[0] = self.status1;
                self.n_salida = 1;
            }
            1 => {
                self.salida[0] = self.status2;
                self.n_salida = 1;
            }
            2 => {
                self.salida[..7].copy_from_slice(&[bcd(a), bcd(m), bcd(d), bcd(dow), bcd(h), bcd(mi), bcd(s)]);
                self.n_salida = 7;
            }
            3 => {
                self.salida[..3].copy_from_slice(&[bcd(h), bcd(mi), bcd(s)]);
                self.n_salida = 3;
            }
            _ => {
                self.salida = [0; 8];
                self.n_salida = 1;
            }
        }
    }

    fn byte_completo(&mut self, b: u8) {
        if self.pos == 0 {
            // comando: puede llegar con el bit 7 primero (lo normal) o al revés
            let c = if (b & 0xF0) == 0x60 { b } else { invertir(b) };
            // `acum` se arma con el primer bit en el bit 0, así que el comando en orden normal es la inversión
            let c = if (invertir(b) & 0xF0) == 0x60 { invertir(b) } else { c };
            self.reg = (c >> 1) & 7;
            self.lectura = c & 1 != 0;
            if self.lectura {
                self.preparar_lectura();
                self.bit_salida = 0;
            }
        } else if !self.lectura {
            if self.reg == 0 {
                self.status1 = b & 0x0F | (self.status1 & 0xF0);
            } else if self.reg == 1 {
                self.status2 = b;
            }
        }
        self.pos += 1;
    }
}

impl Sistema {
    pub fn rtc_leer(&mut self) -> u16 {
        let r = &self.rtc;
        let mut v = r.puerto & !1;
        if r.puerto & 0x10 == 0 {
            v |= r.out_bit as u16;
        } else {
            v |= r.puerto & 1;
        }
        v
    }

    pub fn rtc_escribir(&mut self, v: u16) {
        let r = &mut self.rtc;
        let (cs, clk, dato) = (v & 4 != 0, v & 2 != 0, (v & 1) as u8);
        let escribiendo = v & 0x10 != 0;
        if cs && !r.cs {
            r.bits = 0;
            r.acum = 0;
            r.pos = 0;
            r.bit_salida = 0;
        }
        if !cs && r.cs {
            r.pos = 0;
        }
        // El dato de salida cambia en el flanco de BAJADA del reloj (el juego lo lee con el reloj en bajo).
        if cs && !clk && r.clk && r.lectura && r.pos > 0 {
            let i = (r.pos - 1).min(r.n_salida.saturating_sub(1));
            r.out_bit = (r.salida[i] >> r.bit_salida) & 1;
            r.bit_salida += 1;
            if r.bit_salida == 8 {
                r.bit_salida = 0;
                r.pos += 1;
            }
        }
        if cs && clk && !r.clk {
            if escribiendo || r.pos == 0 {
                // el comando siempre entra por el pin de datos
                r.acum |= dato << r.bits;
                r.bits += 1;
                if r.bits == 8 {
                    let b = r.acum;
                    r.bits = 0;
                    r.acum = 0;
                    r.byte_completo(b);
                }
            }
        }
        r.cs = cs;
        r.clk = clk;
        r.puerto = v & 0x7F;
    }
}

crate::campos!(Rtc { puerto, cs, clk, bits, acum, pos, reg, lectura, salida, n_salida, bit_salida, out_bit, status1, status2 });
