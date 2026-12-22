//! Exporta la escena 3D para que la dibuje la GPU del navegador: vértices ya transformados, lotes por estado y
//! texturas decodificadas a RGBA (cada una se entrega una sola vez; se reconocen por su contenido).
//!
//! El dibujo por software sigue haciéndose a resolución nativa: con él se sabe en qué píxeles de la pantalla se ve el 3D.

use crate::gx::{muestrear, Lista, MemTex, Poligono};
use std::collections::HashMap;

/// Números por vértice: x, y (píxeles nativos), z (-1..1), 1/w, r, g, b (0..1), s, t (téxeles), normal (0,0,0 si no usa luces).
pub const POR_VERTICE: usize = 12;
/// Enteros por lote: primer vértice, cantidad, textura (0 = sin), atributos, formato de textura, ancho, alto, pasada.
pub const POR_LOTE: usize = 8;
/// Enteros por textura nueva: número, ancho, alto, posición en `tex_datos` (bytes), envoltura (bits 0-3: repite s/t, espejo s/t).
pub const POR_TEXTURA: usize = 5;
/// Al pasar de esta cantidad de texturas conocidas se empieza de nuevo (el navegador libera las viejas).
const MAX_TEXTURAS: usize = 3000;

#[derive(Default, Clone)]
pub struct Escena {
    pub verts: Vec<f32>,
    pub lotes: Vec<u32>,
    /// 0 vértices, 1 lotes, 2 fondo, 3 DISP3DCNT, 4 primera textura vigente, 5 color de niebla, 6 inicio de niebla (f32),
    /// 7 número de escena, 8-15 bordes, 16-47 toon, 48-81 tabla de niebla,
    /// 82-84 dirección de la luz principal (f32), 85 su color, 86 si la profundidad es w
    pub info: Vec<u32>,
}

#[derive(Default)]
pub struct Malla {
    pub activa: bool,
    /// la última escena dibujada (se verá en el cuadro siguiente) y la que corresponde a la imagen que está en pantalla
    pub nueva: Escena,
    pub hay_nueva: bool,
    pub visible: Escena,
    pub tex_info: Vec<u32>,
    pub tex_datos: Vec<u8>,
    /// por píxel de la pantalla del motor A: 1 = se ve el 3D (entero o en parte), 2 = el 2D lo tapa, 0 = ahí no hay 3D
    pub mascara: Vec<u8>,
    /// lo que se suma al 3D en cada píxel: color del 2D (y de los fundidos) y, en el alfa, cuánto del 3D queda tapado.
    /// Color final = capa.rgb + (1 - capa.a) × 3D
    pub capa: Vec<u32>,
    /// número de textura y si tiene téxeles vacíos de verdad
    conocidas: HashMap<u64, (u32, bool)>,
    del_cuadro: HashMap<(u32, u32), (u32, bool)>,
    siguiente: u32,
    primera: u32,
    serie: u32,
    version: u32,
}

#[inline]
fn mezclar(h: u64, v: u64) -> u64 {
    let x = (h ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^ (x >> 29)
}

fn resumir(mem: &MemTex, a: u32, n: usize, mut h: u64) -> u64 {
    let s = mem.slot[((a >> 17) & 3) as usize];
    let o = (a & 0x1FFFF) as usize;
    if s != u32::MAX && o + n <= 0x20000 {
        if let Some(d) = mem.vram.get(s as usize + o..s as usize + o + n) {
            let mut c = d.chunks_exact(8);
            for b in &mut c {
                h = mezclar(h, u64::from_le_bytes(b.try_into().unwrap()));
            }
            for b in c.remainder() {
                h = mezclar(h, *b as u64);
            }
            return h;
        }
    }
    for i in 0..n as u32 {
        h = mezclar(h, mem.byte(a + i) as u64);
    }
    h
}

impl Malla {
    pub fn activar(&mut self, si: bool) {
        let sig = self.siguiente.max(1);
        *self = Malla { activa: si, siguiente: sig, primera: sig, serie: self.serie, ..Malla::default() };
        if si {
            self.mascara = vec![0; crate::gx::ANCHO * crate::gx::ALTO];
            self.capa = vec![0; crate::gx::ANCHO * crate::gx::ALTO];
        }
    }

    fn huella(mem: &MemTex, p: &Poligono) -> u64 {
        let fmt = (p.tex >> 26) & 7;
        let n = (8usize << ((p.tex >> 20) & 7)) * (8usize << ((p.tex >> 23) & 7));
        let base = (p.tex & 0xFFFF) * 8;
        let (bytes, colores) = match fmt {
            1 => (n, 32),
            2 => (n / 4, 4),
            3 => (n / 2, 16),
            4 => (n, 256),
            5 => (n / 4, 0),
            6 => (n, 8),
            _ => (n * 2, 0),
        };
        // los bits de dirección y de transformación de coordenadas no cambian la imagen
        let mut h = resumir(mem, base, bytes, mezclar(1, (p.tex & 0x3FFF_0000) as u64));
        let pb = p.pal * if fmt == 2 { 8 } else { 16 };
        for i in 0..colores {
            h = mezclar(h, mem.pal(pb + i * 2) as u64);
        }
        if fmt == 5 {
            let info = (1 << 17) | if (base >> 17) & 2 != 0 { 0x1_0000 } else { 0 } | ((base & 0x1FFFF) >> 1);
            let mut previo = u32::MAX;
            for b in 0..(n / 16) as u32 {
                let i = mem.media(info + b * 2) as u32;
                h = mezclar(h, i as u64);
                if i != previo {
                    previo = i;
                    let q = pb + (i & 0x3FFF) * 4;
                    for k in 0..4 {
                        h = mezclar(h, mem.pal(q + k * 2) as u64);
                    }
                }
            }
        }
        h
    }

    fn textura(&mut self, mem: &MemTex, p: &Poligono) -> u32 {
        let clave = (p.tex & 0x3FFF_FFFF, p.pal);
        if let Some(&t) = self.del_cuadro.get(&clave) {
            return t.0;
        }
        let h = Self::huella(mem, p);
        let id = match self.conocidas.get(&h) {
            Some(&t) => t,
            None => {
                let t = self.siguiente;
                self.siguiente += 1;
                let mut huecos = false;
                let (w, a) = (8u32 << ((p.tex >> 20) & 7), 8u32 << ((p.tex >> 23) & 7));
                self.tex_info.extend_from_slice(&[t, w, a, self.tex_datos.len() as u32, (p.tex >> 16) & 15]);
                self.tex_datos.reserve((w * a * 4) as usize);
                for y in 0..a {
                    for x in 0..w {
                        let (r, g, b, al) = muestrear(mem, p, x as f32 + 0.5, y as f32 + 0.5);
                        huecos |= al == 0;
                        self.tex_datos.extend_from_slice(&[r as u8, g as u8, b as u8, (al * 255 / 31) as u8]);
                    }
                }
                self.conocidas.insert(h, (t, huecos));
                (t, huecos)
            }
        };
        self.del_cuadro.insert(clave, id);
        id.0
    }

    /// Si la textura del polígono (ya exportada) deja ver a través de algún téxel.
    pub fn tiene_huecos(&self, p: &Poligono) -> bool {
        self.del_cuadro.get(&(p.tex & 0x3FFF_FFFF, p.pal)).map_or(true, |t| t.1)
    }

    /// Prepara la escena: primero los opacos y después los translúcidos y las sombras, en el orden del juego.
    pub fn exportar(&mut self, lista: &Lista, mem: &MemTex, texturas: bool, info: Vec<u32>, version: u32) {
        // sin cambios en los bancos de texturas, lo reconocido en el cuadro anterior sigue valiendo
        if self.version != version {
            self.version = version;
            self.del_cuadro.clear();
        }
        if self.conocidas.len() > MAX_TEXTURAS {
            self.conocidas.clear();
            self.del_cuadro.clear();
            self.primera = self.siguiente;
        }
        let mut e = std::mem::take(&mut self.nueva);
        e.verts.clear();
        e.lotes.clear();
        for pasada in 0..2u32 {
            for p in &lista.p {
                let alfa = (p.attr >> 16) & 31;
                let sombra = (p.attr >> 4) & 3 == 3;
                let mascara = sombra && (p.attr >> 24) & 63 == 0;
                if (alfa == 0 && !mascara) || (pasada == 1) != (alfa < 31 || sombra) {
                    continue;
                }
                let vs = lista.vertices(p);
                if vs.iter().any(|v| !(v.iw > 0.0) || !v.x.is_finite() || !v.y.is_finite()) {
                    continue;
                }
                let fmt = (p.tex >> 26) & 7;
                let t = if texturas && fmt != 0 { self.textura(mem, p) } else { 0 };
                // atributos que cambian el dibujo: modo, profundidad, niebla, alfa e identificador
                let attr = p.attr & 0x3F1F_C830;
                let nl = e.lotes.len();
                let sigue = nl > 0 && e.lotes[nl - 6] == t && e.lotes[nl - 5] == attr && e.lotes[nl - 1] == pasada && !sombra;
                if !sigue {
                    let color0 = (p.tex >> 29) & 1;
                    e.lotes.extend_from_slice(&[
                        (e.verts.len() / POR_VERTICE) as u32, 0, t, attr, fmt | color0 << 3,
                        8 << ((p.tex >> 20) & 7), 8 << ((p.tex >> 23) & 7), pasada,
                    ]);
                }
                for i in 1..vs.len() - 1 {
                    for v in [&vs[0], &vs[i], &vs[i + 1]] {
                        e.verts.extend_from_slice(&[v.x, v.y, v.z, v.iw, v.r / 31.0, v.g / 31.0, v.b / 31.0, v.s, v.t, v.n[0], v.n[1], v.n[2]]);
                    }
                }
                let nl = e.lotes.len();
                e.lotes[nl - 7] += (p.n - 2) * 3;
            }
        }
        self.serie = self.serie.wrapping_add(1);
        e.info = info;
        e.info[0] = (e.verts.len() / POR_VERTICE) as u32;
        e.info[1] = (e.lotes.len() / POR_LOTE) as u32;
        e.info[4] = self.primera;
        e.info[7] = self.serie;
        self.nueva = e;
        self.hay_nueva = true;
    }

    /// Separa una línea ya compuesta en «parte del 3D» y «el resto». `queda` (0..16) es lo que deja pasar el brillo maestro.
    pub fn linea(&mut self, y: usize, pantalla: &[u32], tresd: &[u32], peso: &[u8], queda: u32) {
        let n = crate::gx::ANCHO;
        let mascara = &mut self.mascara[y * n..(y + 1) * n];
        let capa = &mut self.capa[y * n..(y + 1) * n];
        // lo más común: la línea entera es 3D sin nada encima
        if queda == 16 && peso.iter().all(|&p| p == 16) && tresd.iter().all(|&t| t != 0) {
            mascara.fill(1);
            capa.fill(0);
            return;
        }
        for x in 0..n {
            let (c, t) = (pantalla[x], tresd[x]);
            let g = peso[x] as u32 * queda; // 0..256: cuánto del 3D llega al color final
            (mascara[x], capa[x]) = if t == 0 {
                (0, c | 0xFF00_0000)
            } else if g == 0 {
                (2, c | 0xFF00_0000)
            } else if g == 256 {
                (1, 0)
            } else {
                let r = |s: u32| (((c >> s) & 255) as i32 - (((t >> s) & 255) * g / 256) as i32).max(0) as u32;
                (1, (255 - (g * 255 / 256)) << 24 | r(16) << 16 | r(8) << 8 | r(0))
            };
        }
    }

    /// Al terminar un cuadro: la escena anterior pasa a ser la visible.
    pub fn cerrar_cuadro(&mut self) {
        if self.hay_nueva {
            std::mem::swap(&mut self.nueva, &mut self.visible);
            self.hay_nueva = false;
        }
    }
}
