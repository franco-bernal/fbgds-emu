//! Sonido del DS: 16 canales (PCM8, PCM16, ADPCM, PSG y ruido) mezclados a 32768 Hz estéreo.
//! Los registros (0x04000400..0x0400051F del ARM7) los programa el controlador de sonido del propio juego;
//! aquí solo se leen, se avanza cada canal y se mezcla. Sin las unidades de captura de sonido.

use crate::sistema::Sistema;

/// Tasa de salida real del DS: una muestra cada 1024 ciclos de 33,513982 MHz (≈ 32728 Hz).
pub const TASA: f64 = 33_513_982.0 / 1024.0;
/// Reloj del temporizador de sonido (33,513982 MHz / 2).
const RELOJ: f64 = 16_756_991.0;
const MAX_SALIDA: usize = 32768 * 2; // un segundo de audio estéreo como máximo en cola

const INDICE_ADPCM: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
const PASO_ADPCM: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544,
    598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635,
    13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

#[derive(Clone, Copy, Default)]
struct Canal {
    activo: bool,
    dir: u32,
    pos: u32,      // índice de muestra (PCM) o de nibble (ADPCM)
    inicio_bucle: u32,
    total: u32,
    frac: f64,
    actual: i32,   // última muestra de 16 bits
    previo: i32,   // la anterior (para interpolar)
    pred: i32,
    indice: i32,
    pred_bucle: i32,
    indice_bucle: i32,
    lfsr: u32,
    fase: u32,
}

pub struct Audio {
    canales: [Canal; 16],
    acumulado: f64,
    pub salida: Vec<i16>,
}

impl Default for Audio {
    fn default() -> Self {
        Audio { canales: [Canal::default(); 16], acumulado: 0.0, salida: Vec::new() }
    }
}

impl Sistema {
    fn io7_32(&self, off: usize) -> u32 {
        u32::from_le_bytes([self.io7[off], self.io7[off + 1], self.io7[off + 2], self.io7[off + 3]])
    }

    /// Se llama una vez por línea de pantalla: genera las muestras que corresponden a ese tiempo.
    pub fn audio_linea(&mut self) {
        self.audio.acumulado += 2130.0 / 1024.0; // ciclos por línea / ciclos por muestra
        let n = self.audio.acumulado as usize;
        self.audio.acumulado -= n as f64;
        if n == 0 {
            return;
        }
        let maestro = self.io7_32(0x500);
        let activo_global = maestro & 0x8000 != 0;
        for i in 0..16 {
            self.audio_sincronizar(i);
        }
        // los registros de cada canal no cambian dentro de una llamada: se leen una sola vez
        let mut cfg = [(0u32, 0.0f64, 0.0f32, 0.0f32, 0.0f32); 16];
        for i in 0..16 {
            if !self.audio.canales[i].activo {
                continue;
            }
            let base = 0x400 + i * 16;
            let cnt = self.io7_32(base);
            let tmr = (self.io7[base + 8] as u32 | (self.io7[base + 9] as u32) << 8) as f64;
            let periodo = (65536.0 - tmr).max(1.0);
            let pasos = RELOJ / TASA / periodo;
            let vol = (cnt & 0x7F) as f32 / 128.0;
            let div = match (cnt >> 8) & 3 {
                0 => 1.0,
                1 => 0.5,
                2 => 0.25,
                _ => 1.0 / 16.0,
            };
            let pan = ((cnt >> 16) & 0x7F) as f32;
            cfg[i] = (cnt, pasos, vol, div, pan);
        }
        for _ in 0..n {
            let (mut l, mut r) = (0.0f32, 0.0f32);
            for i in 0..16 {
                if !self.audio.canales[i].activo {
                    continue;
                }
                let (cnt, pasos, vol, div, pan) = cfg[i];
                self.audio.canales[i].frac += pasos;
                while self.audio.canales[i].frac >= 1.0 && self.audio.canales[i].activo {
                    self.audio.canales[i].frac -= 1.0;
                    self.audio.canales[i].previo = self.audio.canales[i].actual;
                    self.audio_paso(i, cnt);
                }
                let c = &self.audio.canales[i];
                // PCM y ADPCM se interpolan entre muestras (como hace melonDS); PSG y ruido no.
                let con_muestras = i < 8 || (cnt >> 29) & 3 != 3;
                let s = if con_muestras { (c.previo as f32 + (c.actual - c.previo) as f32 * c.frac as f32) / 32768.0 } else { c.actual as f32 / 32768.0 };
                let v = s * vol * div;
                l += v * (128.0 - pan) / 128.0;
                r += v * pan / 128.0;
            }
            let mv = maestro & 0x7F;
            let m = (if mv == 127 { 128 } else { mv }) as f32 / 128.0;
            let (l, r) = if activo_global { ((l * m).clamp(-1.0, 1.0), (r * m).clamp(-1.0, 1.0)) } else { (0.0, 0.0) };
            if self.audio.salida.len() >= MAX_SALIDA {
                self.audio.salida.drain(0..2);
            }
            self.audio.salida.push((l * 32767.0) as i16);
            self.audio.salida.push((r * 32767.0) as i16);
        }
    }

    /// Arranca o detiene el canal según su bit de «ocupado» (bit 31 de SOUNDxCNT).
    fn audio_sincronizar(&mut self, i: usize) {
        let base = 0x400 + i * 16;
        let cnt = self.io7_32(base);
        let ocupado = cnt & 0x8000_0000 != 0;
        if !ocupado {
            self.audio.canales[i].activo = false;
            return;
        }
        if self.audio.canales[i].activo {
            return;
        }
        let formato = (cnt >> 29) & 3;
        let sad = self.io7_32(base + 4) & 0x07FF_FFFC;
        let pnt = (self.io7[base + 10] as u32 | (self.io7[base + 11] as u32) << 8) as u32;
        let len = self.io7_32(base + 12) & 0x3F_FFFF;
        let mut c = Canal { activo: true, dir: sad, lfsr: 0x7FFF, ..Default::default() };
        match formato {
            0 => {
                c.inicio_bucle = pnt * 4;
                c.total = (pnt + len) * 4;
            }
            1 => {
                c.inicio_bucle = pnt * 2;
                c.total = (pnt + len) * 2;
            }
            2 => {
                let cab = self.audio_leer32(sad);
                c.pred = (cab & 0xFFFF) as i16 as i32;
                c.indice = (((cab >> 16) & 0x7F) as i32).min(88);
                c.actual = c.pred;
                c.pos = 8;
                c.inicio_bucle = pnt * 8;
                c.total = (pnt + len) * 8;
                c.pred_bucle = c.pred;
                c.indice_bucle = c.indice;
            }
            _ => {}
        }
        if i < 8 {
            // los canales 0..7 solo reproducen muestras; los PSG/ruido empiezan en 8
        }
        if formato == 3 && i < 8 {
            // formato 3 en canales 0..7: no válido
            c.activo = false;
        }
        self.audio.canales[i] = c;
    }

    fn audio_leer32(&mut self, a: u32) -> u32 {
        let b = |s: &mut Sistema, o: u32| s.leer_byte7(a + o) as u32;
        b(self, 0) | b(self, 1) << 8 | b(self, 2) << 16 | b(self, 3) << 24
    }

    fn audio_paso(&mut self, i: usize, cnt: u32) {
        let formato = (cnt >> 29) & 3;
        let repeticion = (cnt >> 27) & 3;
        if i >= 8 && formato == 3 {
            let c = &mut self.audio.canales[i];
            if i >= 14 {
                let acarreo = c.lfsr & 1;
                c.lfsr >>= 1;
                if acarreo != 0 {
                    c.lfsr ^= 0x6000;
                    c.actual = -0x7FFF;
                } else {
                    c.actual = 0x7FFF;
                }
            } else {
                let duty = (cnt >> 24) & 7;
                c.actual = if c.fase < 7 - duty { -0x7FFF } else { 0x7FFF };
                c.fase = (c.fase + 1) & 7;
            }
            return;
        }
        let (dir, pos, total, inicio) = {
            let c = &self.audio.canales[i];
            (c.dir, c.pos, c.total, c.inicio_bucle)
        };
        if pos >= total {
            if repeticion & 1 != 0 {
                let c = &mut self.audio.canales[i];
                c.pos = inicio;
                c.pred = c.pred_bucle;
                c.indice = c.indice_bucle;
            } else if repeticion == 2 {
                self.audio.canales[i].activo = false;
                self.audio.canales[i].actual = 0;
                self.io7[0x400 + i * 16 + 3] &= 0x7F;
                return;
            } else {
                return; // modo manual: no rebobina ni se apaga; se queda con la última muestra
            }
        }
        let pos = self.audio.canales[i].pos;
        match formato {
            0 => {
                let v = self.leer_byte7(dir + pos) as i8 as i32;
                let c = &mut self.audio.canales[i];
                c.actual = v << 8;
                c.pos += 1;
            }
            1 => {
                let lo = self.leer_byte7(dir + pos * 2) as u16;
                let hi = self.leer_byte7(dir + pos * 2 + 1) as u16;
                let c = &mut self.audio.canales[i];
                c.actual = (lo | hi << 8) as i16 as i32;
                c.pos += 1;
            }
            2 => {
                if pos == inicio {
                    let c = &mut self.audio.canales[i];
                    c.pred_bucle = c.pred;
                    c.indice_bucle = c.indice;
                }
                let byte = self.leer_byte7(dir + pos / 2) as u32;
                let n = if pos & 1 == 0 { byte & 15 } else { byte >> 4 } as i32;
                let c = &mut self.audio.canales[i];
                let paso = PASO_ADPCM[c.indice as usize];
                let mut dif = paso >> 3;
                if n & 1 != 0 {
                    dif += paso >> 2;
                }
                if n & 2 != 0 {
                    dif += paso >> 1;
                }
                if n & 4 != 0 {
                    dif += paso;
                }
                c.pred = if n & 8 != 0 { c.pred - dif } else { c.pred + dif }.clamp(-0x7FFF, 0x7FFF);
                c.indice = (c.indice + INDICE_ADPCM[(n & 7) as usize]).clamp(0, 88);
                c.actual = c.pred;
                c.pos += 1;
            }
            _ => {}
        }
    }
}

crate::campos!(Canal { activo, dir, pos, inicio_bucle, total, frac, actual, previo, pred, indice, pred_bucle, indice_bucle, lfsr, fase });
crate::campos!(Audio { canales, acumulado });
