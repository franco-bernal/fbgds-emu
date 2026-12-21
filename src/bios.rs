//! BIOS de alto nivel: las llamadas SWI más usadas, resueltas en Rust.

use crate::{Bus, Cpu};

fn volver_mismo_swi(c: &mut Cpu) {
    // r15 ya apunta a esta instrucción + 8 (ARM) o + 4 (THUMB); con `saltado` no avanza y se repite.
    c.saltado = true;
}

pub fn llamar<B: Bus>(b: &mut B, c: &mut Cpu, n: u8, es9: bool, flags_irq: u32, ime_off: u32) -> bool {
    let _ = ime_off;
    if crate::traza("TRAZA_SWI_TODAS") {
        eprintln!("SWI9={} {:#x} r0={:x} r1={:x} r2={:x}", es9, n, c.r[0], c.r[1], c.r[2]);
    }
    match n {
        0x03 => {
            // WaitByLoop: cada vuelta son 4 ciclos; los juegos dependen de este retraso para sincronizar los dos procesadores
            c.pausa = c.r[0].saturating_mul(2);
            true
        }
        0x04 | 0x05 => {
            // IntrWait / VBlankIntrWait: se repite la instrucción hasta que el controlador del juego ponga el bit
            let (descartar, mascara) = if c.esperando { (0, c.r[1]) } else if n == 5 { (1, 1) } else { (c.r[0], c.r[1]) };
            let dir = flags_irq;
            let mut v = b.leer32(dir);
            if descartar != 0 {
                v &= !mascara;
                b.escribir32(dir, v);
            }
            if v & mascara != 0 {
                b.escribir32(dir, v & !mascara);
                c.r[0] = 0;
                c.esperando = false;
                return true;
            }
            c.r[0] = 0; // en las repeticiones no se vuelven a descartar
            c.esperando = true;
            c.r[1] = mascara;
            // la espera debe poder despertar con la IRQ: se activa IME y se detiene
            b.escribir32(0x0400_0208, 1);
            c.detenido = true;
            volver_mismo_swi(c);
            true
        }
        0x06 => {
            c.detenido = true;
            true
        }
        0x09 => {
            let (num, den) = (c.r[0] as i32, c.r[1] as i32);
            if den == 0 {
                return true;
            }
            let q = num.wrapping_div(den);
            c.r[0] = q as u32;
            c.r[1] = num.wrapping_rem(den) as u32;
            c.r[3] = q.unsigned_abs();
            true
        }
        0x0D => {
            let v = c.r[0];
            let mut r = (v as f64).sqrt() as u32;
            while (r as u64) * (r as u64) > v as u64 {
                r -= 1;
            }
            c.r[0] = r;
            true
        }
        0x0B => {
            let (mut o, mut d, ctl) = (c.r[0], c.r[1], c.r[2]);
            let cuenta = ctl & 0x1F_FFFF;
            let fijo = ctl & (1 << 24) != 0;
            let ancho32 = ctl & (1 << 26) != 0;
            let mut valor = if ancho32 { b.leer32(o) } else { b.leer16(o) as u32 };
            for _ in 0..cuenta {
                if !fijo {
                    valor = if ancho32 { b.leer32(o) } else { b.leer16(o) as u32 };
                    o = o.wrapping_add(if ancho32 { 4 } else { 2 });
                }
                if ancho32 {
                    b.escribir32(d, valor);
                    d = d.wrapping_add(4);
                } else {
                    b.escribir16(d, valor as u16);
                    d = d.wrapping_add(2);
                }
            }
            true
        }
        0x0C => {
            let (mut o, mut d, ctl) = (c.r[0], c.r[1], c.r[2]);
            let cuenta = ((ctl & 0x1F_FFFF) + 7) & !7;
            let fijo = ctl & (1 << 24) != 0;
            let valor = b.leer32(o);
            for _ in 0..cuenta {
                let v = if fijo { valor } else { let x = b.leer32(o); o = o.wrapping_add(4); x };
                b.escribir32(d, v);
                d = d.wrapping_add(4);
            }
            true
        }
        0x0E => {
            let (mut crc, mut dir, len) = (c.r[0] as u16, c.r[1], c.r[2]);
            let tabla = [0xC0C1u16, 0xC181, 0xC301, 0xC601, 0xCC01, 0xD801, 0xF001, 0xA001];
            for _ in 0..len / 2 {
                let w = b.leer16(dir);
                dir = dir.wrapping_add(2);
                for by in [w as u8, (w >> 8) as u8] {
                    crc ^= by as u16;
                    for j in 0..8 {
                        let carry = crc & 1 != 0;
                        crc >>= 1;
                        if carry {
                            crc ^= tabla[j] << (7 - j as u16);
                        }
                    }
                }
            }
            c.r[0] = crc as u32;
            true
        }
        0x11 | 0x12 => {
            // descompresión LZ77
            let (mut o, mut d) = (c.r[0], c.r[1]);
            let cab = b.leer32(o);
            o += 4;
            let tam = (cab >> 8) as usize;
            let mut salida: Vec<u8> = Vec::with_capacity(tam);
            while salida.len() < tam {
                let flags = b.leer8(o);
                o += 1;
                for i in 0..8 {
                    if salida.len() >= tam {
                        break;
                    }
                    if flags & (0x80 >> i) != 0 {
                        let b1 = b.leer8(o) as usize;
                        let b2 = b.leer8(o + 1) as usize;
                        o += 2;
                        let largo = (b1 >> 4) + 3;
                        let desp = (((b1 & 15) << 8) | b2) + 1;
                        for _ in 0..largo {
                            if salida.len() >= tam {
                                break;
                            }
                            let x = if salida.len() >= desp { salida[salida.len() - desp] } else { 0 };
                            salida.push(x);
                        }
                    } else {
                        salida.push(b.leer8(o));
                        o += 1;
                    }
                }
            }
            escribir_bytes(b, d, &salida, n == 0x12);
            d += salida.len() as u32;
            let _ = d;
            true
        }
        0x14 | 0x15 => {
            let (mut o, d) = (c.r[0], c.r[1]);
            let cab = b.leer32(o);
            o += 4;
            let tam = (cab >> 8) as usize;
            let mut salida: Vec<u8> = Vec::with_capacity(tam);
            while salida.len() < tam {
                let f = b.leer8(o);
                o += 1;
                let largo = (f & 0x7F) as usize;
                if f & 0x80 != 0 {
                    let v = b.leer8(o);
                    o += 1;
                    for _ in 0..largo + 3 {
                        salida.push(v);
                    }
                } else {
                    for _ in 0..largo + 1 {
                        salida.push(b.leer8(o));
                        o += 1;
                    }
                }
            }
            salida.truncate(tam);
            escribir_bytes(b, d, &salida, n == 0x15);
            true
        }
        // Solo ARM7: tablas de la BIOS usadas por el controlador de sonido.
        // Seno: exacta (sen(i·π/64)·0x8000). Tono y volumen: aproximadas (no hay BIOS real); sin audio no afectan a nada visible.
        0x1A if !es9 => {
            let i = (c.r[0] & 0x1F) as f64;
            c.r[0] = ((i * std::f64::consts::PI / 64.0).sin() * 32768.0).round().min(65535.0) as u32;
            true
        }
        0x1B if !es9 => {
            let i = (c.r[0].min(0x2FF)) as f64;
            c.r[0] = ((2f64.powf(i / 768.0) - 1.0) * 65536.0).round().min(65535.0) as u32;
            true
        }
        0x1C if !es9 => {
            let i = c.r[0].min(0x2D3) as f64;
            c.r[0] = (0x7F00 as f64 * (i / 723.0).powi(2)).round() as u32;
            true
        }
        _ => {
            if crate::traza("TRAZA_SWI") {
                eprintln!("SWI {:#x} no implementada (ARM{}) r0={:x} r1={:x}", n, if es9 { 9 } else { 7 }, c.r[0], c.r[1]);
            }
            false
        }
    }
}

fn escribir_bytes<B: Bus>(b: &mut B, d: u32, datos: &[u8], en_16: bool) {
    if en_16 {
        for (i, par) in datos.chunks(2).enumerate() {
            let v = par[0] as u16 | (*par.get(1).unwrap_or(&0) as u16) << 8;
            b.escribir16(d + (i as u32) * 2, v);
        }
    } else {
        for (i, v) in datos.iter().enumerate() {
            b.escribir8(d + i as u32, *v);
        }
    }
}

