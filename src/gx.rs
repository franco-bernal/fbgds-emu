//! Motor 3D de la DS: intérprete de comandos de geometría, matrices, iluminación, recorte y
//! rasterizador por software (z-buffer, texturas, transparencia simple).
//!
//! Se ejecuta de forma instantánea (la cola de comandos siempre queda vacía) y dibuja la escena
//! al recibir SWAP_BUFFERS. El resultado queda en `fb` (256×192, 0xAABBGGRR, 0 = transparente).

pub const ANCHO: usize = 256;
pub const ALTO: usize = 192;
/// Marca de «aquí hay 3D» cuando el color lo pone la GPU: negro con alfa 1, distinto de cualquier color del 2D (alfa 255).
/// Al ser negro, lo que el compositor le mezcle encima queda ya separado del 3D.
pub const CUBIERTO: u32 = 0x0100_0000;

type Mat = [f32; 16]; // columna mayor: m[col * 4 + fila]

fn identidad() -> Mat {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

/// a × b (semántica de OpenGL, vectores columna)
fn mult(a: &Mat, b: &Mat) -> Mat {
    let mut r = [0.0; 16];
    for c in 0..4 {
        for f in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[k * 4 + f] * b[c * 4 + k];
            }
            r[c * 4 + f] = s;
        }
    }
    r
}

/// a × b cuando la última fila de `b` es (0, 0, 0, 1): mismas operaciones que `mult`, sin las que multiplican por cero.
fn mult_afin(a: &Mat, b: &Mat) -> Mat {
    let mut r = [0.0; 16];
    for c in 0..4 {
        for f in 0..4 {
            let s = 0.0 + a[f] * b[c * 4] + a[4 + f] * b[c * 4 + 1] + a[8 + f] * b[c * 4 + 2];
            r[c * 4 + f] = if c == 3 { s + a[12 + f] } else { s };
        }
    }
    r
}

fn fx(v: u32) -> f32 {
    (v as i32) as f32 / 4096.0
}

fn bgr_a_rgb(c: u32) -> [f32; 3] {
    [(c & 31) as f32, ((c >> 5) & 31) as f32, ((c >> 10) & 31) as f32]
}

#[derive(Clone, Copy, Default)]
struct Cv {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
    r: f32,
    g: f32,
    b: f32,
    s: f32,
    t: f32,
    n: [f32; 3],
}

#[derive(Clone, Copy, Default)]
pub struct Sv {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub iw: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub s: f32,
    pub t: f32,
    pub n: [f32; 3],
}

/// Polígono de la escena; sus vértices están seguidos en `Lista::v`.
#[derive(Clone, Copy, Default)]
pub struct Poligono {
    pub ini: u32,
    pub n: u32,
    pub attr: u32,
    pub tex: u32,
    pub pal: u32,
}

/// Los polígonos de una escena y todos sus vértices.
#[derive(Default)]
pub struct Lista {
    pub p: Vec<Poligono>,
    pub v: Vec<Sv>,
}

impl Lista {
    #[inline]
    pub fn vertices(&self, p: &Poligono) -> &[Sv] {
        &self.v[p.ini as usize..(p.ini + p.n) as usize]
    }
    fn vaciar(&mut self) {
        self.p.clear();
        self.v.clear();
    }
}

/// Acceso a la memoria de vídeo para las texturas.
pub struct MemTex<'a> {
    pub vram: &'a [u8],
    pub slot: [u32; 4],   // desplazamiento en `vram` de cada ranura de 128 KB (u32::MAX = sin asignar)
    /// cambia cada vez que el procesador pudo tocar los bancos de texturas o su paleta
    pub version: u32,
    pub paleta: [u32; 8], // idem para las páginas de 16 KB de la paleta de texturas
}

impl<'a> MemTex<'a> {
    pub fn byte(&self, a: u32) -> u8 {
        let s = self.slot[((a >> 17) & 3) as usize];
        if s == u32::MAX {
            return 0;
        }
        self.vram.get(s as usize + (a & 0x1FFFF) as usize).copied().unwrap_or(0)
    }
    pub fn media(&self, a: u32) -> u16 {
        self.byte(a) as u16 | (self.byte(a + 1) as u16) << 8
    }
    #[inline(always)]
    pub fn pal(&self, a: u32) -> u16 {
        let p = self.paleta[((a >> 14) & 7) as usize];
        if p == u32::MAX {
            return 0;
        }
        let i = p as usize + (a & 0x3FFF) as usize;
        self.vram.get(i).copied().unwrap_or(0) as u16 | (self.vram.get(i + 1).copied().unwrap_or(0) as u16) << 8
    }
}

pub struct Gx {
    // lectura de la cola
    cmds: [u8; 4],
    ncmd: usize,
    icmd: usize,
    params: Vec<u32>,
    dir_params: Vec<u32>,
    dir_cmd: u8,
    // matrices
    modo: u32,
    proy: Mat,
    pos: Mat,
    vec: Mat,
    tex: Mat,
    pila_proy: Mat,
    pila_pos: Vec<(Mat, Mat)>,
    pila_tex: Mat,
    sp: usize,
    clip: Mat,
    clip_sucia: bool,
    // atributos
    color: [f32; 3],
    /// normal vigente en coordenadas de cámara (cero si el color se fijó a mano) y luz principal de la escena
    nrm: [f32; 3],
    luz_ppal: ([f32; 3], u32),
    s: f32,
    t: f32,
    /// coordenadas de textura como las mandó el juego, antes de transformarlas
    s_juego: f32,
    t_juego: f32,
    attr_pend: u32,
    attr: u32,
    tex_param: u32,
    pal_base: u32,
    viewport: [f32; 4],
    dif: u32,
    amb: u32,
    spe: u32,
    emi: u32,
    luz_dir: [[f32; 3]; 4],
    luz_col: [u32; 4],
    /// tabla de brillo (comando SHININESS, 128 entradas) y si el color especular la usa (bit 15 de SPE_EMI)
    brillo: [u8; 128],
    brillo_usa: bool,
    // vértices
    tipo: u32,
    en_begin: bool,
    vx: [i32; 3], // posición actual 4.12
    cola: Vec<Cv>,
    n_verts: usize,
    // escena
    lista: Lista,
    lista_swap: Lista,
    pub swap_listo: bool,
    pub caja_ok: bool,
    pub panoramico: bool,
    /// Con la GPU dibujando, `fb` solo marca dónde hay 3D (valor `CUBIERTO`), sin color ni profundidad.
    en_cobertura: bool,
    /// cuadros durante los que hay que dibujar completo porque el juego capturó la pantalla hace poco
    pub completo: u32,
    retenida: Lista,
    regs_retenidos: (u32, u32),
    pub swap_pendiente: bool,
    pub swap_param: u32,
    /// la escena en espera (o ya dibujada) compara profundidades por w en vez de z
    por_w: bool,
    pub fb: Vec<u32>,
    zb: Vec<f32>,
    /// plantilla de sombras y número de polígono de cada píxel (solo si la escena tiene sombras)
    st: Vec<u8>,
    ib: Vec<u8>,
    st_sucia: bool,
    st_filas: (usize, usize),
    hay_sombras: bool,
    /// resolución interna: 1 = nativa (256×192), 2 = alta definición (512×384)
    pub esc: usize,
    w: usize,
    h: usize,
    pub fbh: Vec<u32>,
    /// escena para la GPU (solo si está activa)
    pub malla: crate::malla::Malla,
    /// efectos de pantalla: borde/suavizado (id de polígono opaco por píxel), toon y niebla
    eb: Vec<u8>,
    ed: Vec<(u32, u32)>,
    d3: u32,
    toon: [(f32, f32, f32); 32],
    borde_col: [u32; 8],
    niebla_col: (u32, u32, u32, u32),
    niebla_desp: f32,
    niebla_tab: [u8; 34],
    niebla_en: bool,
    cache_pal: Vec<(u32, [u32; 256])>,
}

const PARAMS: [u8; 256] = {
    let mut t = [0u8; 256];
    t[0x10] = 1;
    t[0x12] = 1;
    t[0x13] = 1;
    t[0x14] = 1;
    t[0x16] = 16;
    t[0x17] = 12;
    t[0x18] = 16;
    t[0x19] = 12;
    t[0x1A] = 9;
    t[0x1B] = 3;
    t[0x1C] = 3;
    t[0x20] = 1;
    t[0x21] = 1;
    t[0x22] = 1;
    t[0x23] = 2;
    t[0x24] = 1;
    t[0x25] = 1;
    t[0x26] = 1;
    t[0x27] = 1;
    t[0x28] = 1;
    t[0x29] = 1;
    t[0x2A] = 1;
    t[0x2B] = 1;
    t[0x30] = 1;
    t[0x31] = 1;
    t[0x32] = 1;
    t[0x33] = 1;
    t[0x34] = 32;
    t[0x40] = 1;
    t[0x50] = 1;
    t[0x60] = 1;
    t[0x70] = 3;
    t[0x71] = 2;
    t[0x72] = 1;
    t
};

fn es_comando(c: u8) -> bool {
    matches!(c, 0x00 | 0x10..=0x1C | 0x20..=0x2B | 0x30..=0x34 | 0x40 | 0x41 | 0x50 | 0x60 | 0x70..=0x72)
}

impl Gx {
    pub fn nuevo() -> Gx {
        Gx {
            cmds: [0; 4],
            ncmd: 0,
            icmd: 0,
            params: Vec::new(),
            dir_params: Vec::new(),
            dir_cmd: 0,
            modo: 0,
            proy: identidad(),
            pos: identidad(),
            vec: identidad(),
            tex: identidad(),
            pila_proy: identidad(),
            pila_pos: vec![(identidad(), identidad()); 32],
            pila_tex: identidad(),
            sp: 0,
            clip: identidad(),
            clip_sucia: true,
            color: [31.0; 3],
            nrm: [0.0; 3],
            luz_ppal: ([0.0; 3], 0),
            s: 0.0,
            t: 0.0,
            s_juego: 0.0,
            t_juego: 0.0,
            attr_pend: 0,
            attr: 0,
            tex_param: 0,
            pal_base: 0,
            viewport: [0.0, 0.0, 255.0, 191.0],
            dif: 0,
            amb: 0,
            spe: 0,
            emi: 0,
            luz_dir: [[0.0; 3]; 4],
            luz_col: [0; 4],
            brillo: [0; 128],
            brillo_usa: false,
            tipo: 0,
            en_begin: false,
            vx: [0; 3],
            cola: Vec::new(),
            n_verts: 0,
            lista: Lista::default(),
            lista_swap: Lista::default(),
            swap_listo: false,
            caja_ok: false,
            panoramico: false,
            en_cobertura: false,
            completo: 0,
            retenida: Lista::default(),
            regs_retenidos: (0, 0),
            swap_pendiente: false,
            swap_param: 0,
            por_w: false,
            fb: vec![0; ANCHO * ALTO],
            zb: vec![f32::INFINITY; ANCHO * ALTO],
            st: vec![0; ANCHO * ALTO],
            ib: vec![0; ANCHO * ALTO],
            st_sucia: false,
            st_filas: (ALTO, 0),
            hay_sombras: false,
            esc: 1,
            w: ANCHO,
            h: ALTO,
            fbh: Vec::new(),
            malla: Default::default(),
            eb: vec![0; ANCHO * ALTO],
            ed: Vec::new(),
            d3: 0,
            toon: [(0.0, 0.0, 0.0); 32],
            borde_col: [0; 8],
            niebla_col: (0, 0, 0, 0),
            niebla_desp: 0.0,
            niebla_tab: [0; 34],
            niebla_en: false,
            cache_pal: Vec::new(),
        }
    }

    // ------------------------------------------------------------------ cola de comandos
    /// Escritura en GXFIFO (0x04000400).
    pub fn escribir_fifo(&mut self, w: u32) {
        if self.ncmd == 0 {
            self.cmds = w.to_le_bytes();
            self.ncmd = 4;
            self.icmd = 0;
            self.params.clear();
            self.avanzar();
            return;
        }
        self.params.push(w);
        let c = self.cmds[self.icmd];
        if self.params.len() >= PARAMS[c as usize] as usize {
            let mut p = std::mem::take(&mut self.params);
            self.ejecutar(c, &p);
            p.clear();
            self.params = p;
            self.icmd += 1;
            self.avanzar();
        }
    }

    /// Ejecuta los comandos sin parámetros y se detiene en el siguiente que los necesite.
    fn avanzar(&mut self) {
        while self.icmd < self.ncmd {
            let c = self.cmds[self.icmd];
            let n = PARAMS[c as usize];
            if n > 0 {
                return;
            }
            if es_comando(c) && c != 0 {
                self.ejecutar(c, &[]);
            }
            self.icmd += 1;
        }
        self.ncmd = 0;
    }

    /// Escritura en un puerto de comando directo (0x04000440 – 0x040005FF).
    pub fn escribir_directo(&mut self, a: u32, v: u32) {
        let c = ((a - 0x0400_0400) >> 2) as u8;
        if !es_comando(c) {
            return;
        }
        if self.dir_cmd != c {
            self.dir_params.clear();
            self.dir_cmd = c;
        }
        self.dir_params.push(v);
        if self.dir_params.len() >= PARAMS[c as usize] as usize {
            let mut p = std::mem::take(&mut self.dir_params);
            self.ejecutar(c, &p);
            p.clear();
            self.dir_params = p;
        }
    }

    fn matriz_actual(&mut self) -> &mut Mat {
        match self.modo {
            0 => &mut self.proy,
            1 => &mut self.pos,
            2 => &mut self.pos,
            _ => &mut self.tex,
        }
    }

    fn aplicar(&mut self, f: impl Fn(&Mat) -> Mat) {
        let nueva = f(self.matriz_actual());
        *self.matriz_actual() = nueva;
        if self.modo == 2 {
            self.vec = f(&self.vec);
        }
    }

    fn cargar(&mut self, m: Mat) {
        *self.matriz_actual() = m;
        if self.modo == 2 {
            self.vec = m;
        }
    }

    /// Como `multiplicar`, para matrices con la última fila (0, 0, 0, 1).
    fn multiplicar_afin(&mut self, m: Mat) {
        self.aplicar(|a| mult_afin(a, &m));
    }

    fn multiplicar(&mut self, m: Mat) {
        self.aplicar(|a| mult(a, &m));
    }

    fn ejecutar(&mut self, c: u8, p: &[u32]) {
        if (0x11..=0x1C).contains(&c) {
            self.clip_sucia = true;
        }
        match c {
            0x10 => self.modo = p[0] & 3,
            0x11 => match self.modo {
                0 => self.pila_proy = self.proy,
                3 => self.pila_tex = self.tex,
                _ => {
                    self.pila_pos_push();
                }
            },
            0x12 => {
                let n = ((p[0] & 0x3F) as i32) << 26 >> 26;
                match self.modo {
                    0 => self.proy = self.pila_proy,
                    3 => self.tex = self.pila_tex,
                    _ => self.pila_pos_pop(n),
                }
            }
            0x13 => {
                let i = (p[0] & 0x1F) as usize;
                match self.modo {
                    0 => self.pila_proy = self.proy,
                    3 => self.pila_tex = self.tex,
                    _ => self.pila_pos[i.min(31)] = (self.pos, self.vec),
                }
            }
            0x14 => {
                let i = (p[0] & 0x1F) as usize;
                match self.modo {
                    0 => self.proy = self.pila_proy,
                    3 => self.tex = self.pila_tex,
                    _ => {
                        let (a, b) = self.pila_pos[i.min(31)];
                        self.pos = a;
                        self.vec = b;
                    }
                }
            }
            0x15 => self.cargar(identidad()),
            0x16 => {
                let mut m = [0.0; 16];
                for i in 0..16 {
                    m[i] = fx(p[i]);
                }
                self.cargar(m);
            }
            0x17 => {
                let m = m43(p);
                self.cargar(m);
            }
            0x18 => {
                let mut m = [0.0; 16];
                for i in 0..16 {
                    m[i] = fx(p[i]);
                }
                self.multiplicar(m);
            }
            0x19 => {
                let m = m43(p);
                self.multiplicar_afin(m);
            }
            0x1A => {
                let mut m = identidad();
                for c in 0..3 {
                    for f in 0..3 {
                        m[c * 4 + f] = fx(p[c * 3 + f]);
                    }
                }
                self.multiplicar_afin(m);
            }
            0x1B => {
                // en el modo 2 la escala no se aplica a la matriz de vectores
                let m = self.matriz_actual();
                for c in 0..3 {
                    let e = fx(p[c]);
                    for f in 0..4 {
                        m[c * 4 + f] = 0.0 + m[c * 4 + f] * e;
                    }
                }
            }
            0x1C => {
                let mut m = identidad();
                m[12] = fx(p[0]);
                m[13] = fx(p[1]);
                m[14] = fx(p[2]);
                self.multiplicar_afin(m);
            }
            0x20 => {
                self.color = bgr_a_rgb(p[0]);
                self.nrm = [0.0; 3];
            }
            0x21 => self.normal(p[0]),
            0x22 => {
                let s = (p[0] & 0xFFFF) as i16 as f32 / 16.0;
                let t = (p[0] >> 16) as i16 as f32 / 16.0;
                (self.s_juego, self.t_juego) = (s, t);
                (self.s, self.t) = if (self.tex_param >> 30) == 1 {
                    // (s, t, 1/16, 1/16) × matriz de texturas: el desplazamiento va en dieciseisavos de téxel
                    let m = &self.tex;
                    (s * m[0] + t * m[4] + (m[8] + m[12]) / 16.0, s * m[1] + t * m[5] + (m[9] + m[13]) / 16.0)
                } else {
                    (s, t)
                };
            }
            0x23 => {
                self.vx[0] = (p[0] & 0xFFFF) as i16 as i32;
                self.vx[1] = (p[0] >> 16) as i16 as i32;
                self.vx[2] = (p[1] & 0xFFFF) as i16 as i32;
                self.vertice();
            }
            0x24 => {
                self.vx[0] = (((p[0] & 0x3FF) << 6) as u16 as i16) as i32;
                self.vx[1] = ((((p[0] >> 10) & 0x3FF) << 6) as u16 as i16) as i32;
                self.vx[2] = ((((p[0] >> 20) & 0x3FF) << 6) as u16 as i16) as i32;
                self.vertice();
            }
            0x25 => {
                self.vx[0] = (p[0] & 0xFFFF) as i16 as i32;
                self.vx[1] = (p[0] >> 16) as i16 as i32;
                self.vertice();
            }
            0x26 => {
                self.vx[0] = (p[0] & 0xFFFF) as i16 as i32;
                self.vx[2] = (p[0] >> 16) as i16 as i32;
                self.vertice();
            }
            0x27 => {
                self.vx[1] = (p[0] & 0xFFFF) as i16 as i32;
                self.vx[2] = (p[0] >> 16) as i16 as i32;
                self.vertice();
            }
            0x28 => {
                let d = |v: u32| (((v & 0x3FF) << 6) as u16 as i16 >> 6) as i32;
                self.vx[0] += d(p[0]);
                self.vx[1] += d(p[0] >> 10);
                self.vx[2] += d(p[0] >> 20);
                self.vertice();
            }
            0x29 => self.attr_pend = p[0],
            0x2A => self.tex_param = p[0],
            0x2B => self.pal_base = p[0] & 0x1FFF,
            0x30 => {
                self.dif = p[0] & 0x7FFF;
                self.amb = (p[0] >> 16) & 0x7FFF;
                if p[0] & 0x8000 != 0 {
                    self.color = bgr_a_rgb(self.dif);
                    self.nrm = [0.0; 3];
                }
            }
            0x31 => {
                self.spe = p[0] & 0x7FFF;
                self.brillo_usa = p[0] & 0x8000 != 0;
                self.emi = (p[0] >> 16) & 0x7FFF;
            }
            0x34 => {
                for (i, w) in p.iter().take(32).enumerate() {
                    self.brillo[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
                }
            }
            0x32 => {
                let i = (p[0] >> 30) as usize;
                let c = |v: u32| (((v & 0x3FF) << 6) as u16 as i16 >> 6) as f32 / 512.0;
                let d = [c(p[0]), c(p[0] >> 10), c(p[0] >> 20)];
                let m = &self.vec;
                self.luz_dir[i] = [
                    d[0] * m[0] + d[1] * m[4] + d[2] * m[8],
                    d[0] * m[1] + d[1] * m[5] + d[2] * m[9],
                    d[0] * m[2] + d[1] * m[6] + d[2] * m[10],
                ];
            }
            0x33 => {
                let i = (p[0] >> 30) as usize;
                self.luz_col[i] = p[0] & 0x7FFF;
            }
            0x40 => {
                self.tipo = p[0] & 3;
                self.attr = self.attr_pend;
                self.en_begin = true;
                self.cola.clear();
                self.n_verts = 0;
            }
            0x41 => self.en_begin = false,
            0x50 => {
                self.swap_pendiente = true;
                self.swap_param = p[0];
            }
            0x60 => {
                let x1 = (p[0] & 0xFF) as f32;
                let y1 = ((p[0] >> 8) & 0xFF) as f32;
                let x2 = ((p[0] >> 16) & 0xFF) as f32;
                let y2 = ((p[0] >> 24) & 0xFF) as f32;
                self.viewport = [x1, y1, x2, y2];
            }
            0x70 => self.prueba_caja(p),
            _ => {}
        }
    }

    pub fn leer_clip(&mut self, i: usize) -> u32 {
        let m = mult(&self.proy, &self.pos);
        (m[i & 15] * 4096.0) as i32 as u32
    }
    pub fn leer_vec(&self, i: usize) -> u32 {
        let i = i % 9;
        (self.vec[(i / 3) * 4 + i % 3] * 4096.0) as i32 as u32
    }

    fn prueba_caja(&mut self, p: &[u32]) {
        let c = |v: u32| (v & 0xFFFF) as i16 as f32 / 4096.0;
        let (x, y, z) = (c(p[0]), c(p[0] >> 16), c(p[1]));
        let (w, h, d) = (c(p[1] >> 16), c(p[2]), c(p[2] >> 16));
        let mv = mult(&self.proy, &self.pos);
        let mut e = [Cv::default(); 8];
        for i in 0..8 {
            let v = [x + if i & 1 != 0 { w } else { 0.0 }, y + if i & 2 != 0 { h } else { 0.0 }, z + if i & 4 != 0 { d } else { 0.0 }];
            e[i] = Cv { x: mv[0] * v[0] + mv[4] * v[1] + mv[8] * v[2] + mv[12], y: mv[1] * v[0] + mv[5] * v[1] + mv[9] * v[2] + mv[13], z: mv[2] * v[0] + mv[6] * v[1] + mv[10] * v[2] + mv[14], w: mv[3] * v[0] + mv[7] * v[1] + mv[11] * v[2] + mv[15], ..Cv::default() };
        }
        // casos claros: todo dentro, o todo al mismo lado de un plano (cada cara quedaría recortada entera)
        let kx = if self.panoramico { 1.7 } else { 1.0 };
        let fuera = |v: &Cv| -> u32 {
            (!(v.z + v.w >= 0.0)) as u32 | ((!(v.w - v.z >= 0.0)) as u32) << 1 | ((!(v.x + v.w * kx >= 0.0)) as u32) << 2
                | ((!(v.w * kx - v.x >= 0.0)) as u32) << 3 | ((!(v.y + v.w >= 0.0)) as u32) << 4 | ((!(v.w - v.y >= 0.0)) as u32) << 5
        };
        let (mut algun, mut todos) = (0, 63);
        for v in &e {
            let f = fuera(v);
            algun |= f;
            todos &= f;
        }
        if algun == 0 || todos != 0 {
            self.caja_ok = algun == 0;
            return;
        }
        const CARAS: [[usize; 4]; 6] = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
        self.caja_ok = false;
        // en panorámico se ve más mundo a los lados: el juego no debe descartar lo que ahora entra en pantalla
        let k = if self.panoramico { 1.7 } else { 1.0 };
        for cara in CARAS {
            let mut a: Vec<Cv> = cara.iter().map(|&i| e[i]).collect();
            a = recortar(&a, |v| v.z + v.w);
            a = recortar(&a, |v| v.w - v.z);
            a = recortar(&a, |v| v.x + v.w * k);
            a = recortar(&a, |v| v.w * k - v.x);
            a = recortar(&a, |v| v.y + v.w);
            a = recortar(&a, |v| v.w - v.y);
            if a.len() >= 3 { self.caja_ok = true; return; }
        }
    }

    fn pila_pos_push(&mut self) {
        if self.sp < 31 {
            self.pila_pos[self.sp] = (self.pos, self.vec);
        }
        self.sp = (self.sp + 1).min(32);
    }
    fn pila_pos_pop(&mut self, n: i32) {
        self.sp = (self.sp as i32 - n).clamp(0, 32) as usize;
        let (a, b) = self.pila_pos[self.sp.min(31)];
        self.pos = a;
        self.vec = b;
    }

    /// Coordenadas de textura que salen de la normal (reflejos metálicos) o de la posición del vértice (proyecciones).
    fn textura_desde(&mut self, v: [f32; 3]) {
        let m = &self.tex;
        self.s = self.s_juego + (v[0] * m[0] + v[1] * m[4] + v[2] * m[8]) / 16.0;
        self.t = self.t_juego + (v[0] * m[1] + v[1] * m[5] + v[2] * m[9]) / 16.0;
    }

    fn normal(&mut self, p: u32) {
        let c = |v: u32| (((v & 0x3FF) << 6) as u16 as i16 >> 6) as f32 / 512.0;
        let n = [c(p), c(p >> 10), c(p >> 20)];
        if self.tex_param >> 30 == 2 {
            self.textura_desde(n);
        }
        if self.attr_pend & 0xF == 0 {
            return;
        }
        let m = &self.vec;
        let nn = [
            n[0] * m[0] + n[1] * m[4] + n[2] * m[8],
            n[0] * m[1] + n[1] * m[5] + n[2] * m[9],
            n[0] * m[2] + n[1] * m[6] + n[2] * m[10],
        ];
        self.nrm = nn;
        let l0 = (self.attr_pend & 0xF).trailing_zeros() as usize;
        self.luz_ppal = (self.luz_dir[l0], self.luz_col[l0]);
        let emi = bgr_a_rgb(self.emi);
        let dif = bgr_a_rgb(self.dif);
        let amb = bgr_a_rgb(self.amb);
        let spe = bgr_a_rgb(self.spe);
        let mut col = emi;
        for l in 0..4 {
            if self.attr_pend & (1 << l) == 0 {
                continue;
            }
            let lc = bgr_a_rgb(self.luz_col[l]);
            let d = self.luz_dir[l];
            let i = (-(d[0] * nn[0] + d[1] * nn[1] + d[2] * nn[2])).max(0.0);
            for k in 0..3 {
                col[k] += lc[k] * dif[k] / 31.0 * i + lc[k] * amb[k] / 31.0;
            }
            if spe[0] + spe[1] + spe[2] > 0.0 {
                // reflejo especular (como melonDS): vector medio entre la luz y el ojo, curva cos(2θ) y tabla de brillo opcional
                let h = [d[0] * 0.5, d[1] * 0.5, (d[2] - 1.0) * 0.5];
                let s = (-(h[0] * nn[0] + h[1] * nn[1] + h[2] * nn[2])).clamp(0.0, 1.0);
                let l8 = ((s * 255.0) as i32).clamp(0, 255);
                let mut nivel = ((l8 * l8) >> 7) - 256;
                if nivel < 0 {
                    nivel = 0;
                }
                if nivel > 255 {
                    nivel = 255;
                }
                if self.brillo_usa {
                    nivel = self.brillo[(nivel >> 1) as usize] as i32;
                }
                for k in 0..3 {
                    col[k] += lc[k] * spe[k] * nivel as f32 / 8192.0;
                }
            }
        }
        for k in 0..3 {
            self.color[k] = col[k].min(31.0);
        }
    }

    // ------------------------------------------------------------------ vértices y polígonos
    fn vertice(&mut self) {
        if !self.en_begin {
            return;
        }
        let v = [self.vx[0] as f32 / 4096.0, self.vx[1] as f32 / 4096.0, self.vx[2] as f32 / 4096.0];
        if self.tex_param >> 30 == 3 {
            self.textura_desde(v);
        }
        if self.clip_sucia {
            self.clip = mult(&self.proy, &self.pos);
            self.clip_sucia = false;
        }
        let mv = self.clip;
        let cv = Cv {
            x: mv[0] * v[0] + mv[4] * v[1] + mv[8] * v[2] + mv[12],
            y: mv[1] * v[0] + mv[5] * v[1] + mv[9] * v[2] + mv[13],
            z: mv[2] * v[0] + mv[6] * v[1] + mv[10] * v[2] + mv[14],
            w: mv[3] * v[0] + mv[7] * v[1] + mv[11] * v[2] + mv[15],
            r: self.color[0],
            g: self.color[1],
            b: self.color[2],
            s: self.s,
            t: self.t,
            n: self.nrm,
        };
        self.cola.push(cv);
        self.n_verts += 1;
        let n = self.cola.len();
        match self.tipo {
            0 if n == 3 => {
                let p = [self.cola[0], self.cola[1], self.cola[2]];
                self.cola.clear();
                self.poligono(&p);
            }
            1 if n == 4 => {
                let p = [self.cola[0], self.cola[1], self.cola[2], self.cola[3]];
                self.cola.clear();
                self.poligono(&p);
            }
            2 if n >= 3 => {
                let i = self.n_verts;
                let (a, b, c) = (self.cola[n - 3], self.cola[n - 2], self.cola[n - 1]);
                let p = if i % 2 == 1 { [a, b, c] } else { [b, a, c] };
                if n > 3 {
                    self.cola.remove(0);
                }
                self.poligono(&p);
            }
            3 if n >= 4 && n % 2 == 0 => {
                let p = [self.cola[n - 4], self.cola[n - 3], self.cola[n - 1], self.cola[n - 2]];
                self.cola.drain(0..2);
                self.poligono(&p);
            }
            _ => {}
        }
    }

    fn poligono(&mut self, vs: &[Cv]) {
        if self.lista.p.len() >= 4096 {
            return;
        }
        // camino rápido: si ningún vértice queda fuera de los planos cercano y lejano, no hay nada que recortar
        let dentro = vs.iter().all(|v| v.z + v.w >= 0.0 && v.w - v.z >= 0.0);
        let recortado: Vec<Cv>;
        let a: &[Cv] = if dentro {
            vs
        } else {
            let t = recortar(vs, |v| v.z + v.w); // plano cercano: z >= -w
            recortado = recortar(&t, |v| v.w - v.z); // plano lejano: z <= w
            &recortado
        };
        if a.len() < 3 {
            return;
        }
        let [x1, y1, x2, y2] = self.viewport;
        let esc_f = self.esc as f32;
        let (ancho, alto) = (x2 - x1 + 1.0, y2 - y1 + 1.0);
        let n = a.len().min(10);
        // primero la posición de tres vértices: muchos polígonos miran hacia atrás y no hace falta más
        let pantalla = |c: &Cv| {
            let iw = 1.0 / c.w;
            let nx = c.x * iw;
            let ny = c.y * iw;
            ((x1 + (nx + 1.0) * 0.5 * ancho) * esc_f, (191.0 - (y1 + (ny + 1.0) * 0.5 * alto)) * esc_f, iw)
        };
        let p3 = [pantalla(&a[0]), pantalla(&a[1]), pantalla(&a[2])];
        // orientación (pantalla con y hacia abajo → se invierte el signo)
        let cruz = (p3[1].0 - p3[0].0) * (p3[2].1 - p3[0].1) - (p3[2].0 - p3[0].0) * (p3[1].1 - p3[0].1);
        let frontal = cruz < 0.0;
        let dibuja = if frontal { self.attr & 0x80 != 0 } else { self.attr & 0x40 != 0 };
        if !dibuja || cruz == 0.0 {
            return;
        }
        let ini = self.lista.v.len() as u32;
        for (i, c) in a[..n].iter().enumerate() {
            let (x, y, iw) = if i < 3 { p3[i] } else { pantalla(c) };
            self.lista.v.push(Sv { x, y, z: c.z * iw, iw, r: c.r, g: c.g, b: c.b, s: c.s, t: c.t, n: c.n });
        }
        self.lista.p.push(Poligono { ini, n: n as u32, attr: self.attr, tex: self.tex_param, pal: self.pal_base });
    }

    // ------------------------------------------------------------------ dibujo
    /// Descarta la escena sin dibujarla.
    pub fn descartar(&mut self) {
        self.lista.vaciar();
    }

    /// Después de cargar un estado: la última escena se vuelve a dibujar, por si el juego no manda otra enseguida.
    pub fn rearmar(&mut self) {
        self.clip_sucia = true;
        self.cache_pal.clear();
        if !self.swap_listo {
            std::mem::swap(&mut self.lista_swap, &mut self.retenida);
            self.swap_listo = true;
        }
    }

    /// SWAP_BUFFERS: la escena queda a la espera; se dibuja en el siguiente VBlank (como en la consola).
    pub fn tomar_swap(&mut self) {
        // se intercambian para reutilizar la memoria ya reservada
        std::mem::swap(&mut self.lista_swap, &mut self.lista);
        self.lista.vaciar();
        // El juego elige con qué se compara la profundidad: z o w (la distancia real). Con w se guarda 1 - 2·wmín/w, que ordena
        // igual que w y además es lineal en pantalla, así el resto del dibujo no distingue un caso del otro.
        self.por_w = self.swap_param & 2 != 0;
        if self.por_w {
            let cerca = self.lista_swap.v.iter().fold(0.0f32, |m, v| if v.iw.is_finite() { m.max(v.iw) } else { m });
            if cerca > 0.0 {
                for v in &mut self.lista_swap.v {
                    v.z = 1.0 - 2.0 * v.iw / cerca;
                }
            }
        }
        self.swap_listo = true;
    }

    /// Pone la escena en espera como lista activa y devuelve la que había (para restaurarla tras renderizar).
    pub fn sacar_swap(&mut self) -> Lista {
        self.swap_listo = false;
        let nueva = std::mem::take(&mut self.lista_swap);
        std::mem::replace(&mut self.lista, nueva)
    }

    pub fn restaurar_lista(&mut self, l: Lista) {
        // la lista ya dibujada vuelve a la espera, vacía, para no reservar memoria en cada cuadro
        let mut usada = std::mem::replace(&mut self.lista, l);
        usada.vaciar();
        self.lista_swap = usada;
    }

    /// Cambia la resolución interna del 3D (1 o 2). Con 2 se dibuja a 512×384 y se reduce a 256×192 para el compositor.
    pub fn fijar_escala(&mut self, e: usize) {
        let e = e.clamp(1, 3);
        if e == self.esc {
            return;
        }
        self.esc = e;
        self.w = ANCHO * e;
        self.h = ALTO * e;
        let n = self.w * self.h;
        self.zb = vec![f32::INFINITY; n];
        self.st = vec![0; n];
        self.ib = vec![0; n];
        self.eb = vec![0; n];
        self.st_filas = (self.h, 0);
        self.st_sucia = false;
        self.fbh = if e > 1 { vec![0; n] } else { Vec::new() };
    }

    /// Reduce la imagen de alta definición a la resolución nativa (muestra de la esquina de cada bloque).
    fn reducir(&mut self) {
        let e = self.esc;
        let w = self.w;
        for y in 0..ALTO {
            let src = &self.fbh[y * e * w..y * e * w + w];
            let dst = &mut self.fb[y * ANCHO..(y + 1) * ANCHO];
            for x in 0..ANCHO {
                dst[x] = src[x * e];
            }
        }
    }

    /// Lee los registros de efectos (borde 0x330, niebla 0x358-0x37F, toon 0x380) antes de dibujar la escena.
    pub fn fijar_regs(&mut self, io: &[u8]) {
        let r16 = |o: usize| io[o] as u32 | (io[o + 1] as u32) << 8;
        let c8 = |c: u32| -> (u32, u32, u32) { let (r, g, b) = (c & 31, (c >> 5) & 31, (c >> 10) & 31); (r << 3 | r >> 2, g << 3 | g >> 2, b << 3 | b >> 2) };
        for i in 0..8 {
            let (r, g, b) = c8(r16(0x330 + i * 2));
            self.borde_col[i] = 0xFF00_0000 | b << 16 | g << 8 | r;
        }
        for i in 0..32 {
            let (r, g, b) = c8(r16(0x380 + i * 2));
            self.toon[i] = (r as f32, g as f32, b as f32);
        }
        let fc = r16(0x358) | r16(0x35A) << 16;
        let (r, g, b) = c8(fc & 0x7FFF);
        self.niebla_col = (r, g, b, (fc >> 16) & 31);
        self.niebla_desp = (r16(0x35C) & 0x7FFF) as f32;
        let t = |i: usize| (io[0x360 + i.min(31)] & 0x7F) as u8;
        self.niebla_tab[0] = t(0);
        for i in 0..32 {
            self.niebla_tab[i + 1] = t(i);
        }
        self.niebla_tab[33] = t(31);
    }

    /// Si la última escena solo marcó la cobertura, la dibuja completa (el juego va a capturar la pantalla o se apagó la GPU).
    pub fn completar(&mut self, mem: &MemTex) {
        if !self.en_cobertura {
            return;
        }
        let retenida = std::mem::take(&mut self.retenida);
        let en_curso = std::mem::replace(&mut self.lista, retenida);
        let activa = std::mem::replace(&mut self.malla.activa, false);
        let (d3, cc) = self.regs_retenidos;
        self.renderizar(mem, d3, cc);
        self.malla.activa = activa;
        self.lista = en_curso;
    }

    /// Marca en `fb` los píxeles donde habrá 3D. Si el fondo del 3D es opaco son todos y no se recorre nada.
    fn cubrir(&mut self, mem: &MemTex, opaco: bool, texturas: bool) {
        self.fb.fill(if opaco { CUBIERTO } else { 0 });
        if opaco {
            return;
        }
        // píxeles que faltan por fila: las filas completas se saltan (lo normal es que unos pocos polígonos cubran casi todo)
        let mut faltan = [ANCHO as u16; ALTO];
        let mut total = (ANCHO * ALTO) as u32;
        // primero los polígonos llenos, que no necesitan mirar la textura
        for con_huecos in [false, true] {
            for p in &self.lista.p {
                if (p.attr >> 16) & 31 == 0 || (p.attr >> 4) & 3 == 3 {
                    continue;
                }
                let calada = texturas && (p.tex >> 26) & 7 != 0 && self.malla.tiene_huecos(p);
                if calada != con_huecos {
                    continue;
                }
                let v = self.lista.vertices(p);
                for k in 1..v.len() - 1 {
                    let (a, b, c) = (&v[0], &v[k], &v[k + 1]);
                    let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
                    if !(area.abs() >= 1e-6) {
                        continue;
                    }
                    let inv = 1.0 / area;
                    let y0 = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
                    let y1 = a.y.max(b.y).max(c.y).ceil().clamp(0.0, ALTO as f32) as usize;
                    let xmin = a.x.min(b.x).min(c.x).max(0.0);
                    let xmax = a.x.max(b.x).max(c.x).min(ANCHO as f32);
                    let (d0, d1) = ((b.y - c.y) * inv, (c.y - a.y) * inv);
                    for y in y0..y1 {
                        if faltan[y] == 0 {
                            continue;
                        }
                        let py = y as f32 + 0.5;
                        let e0 = (b.x * (c.y - py) - c.x * (b.y - py)) * inv;
                        let e1 = (c.x * (a.y - py) - a.x * (c.y - py)) * inv;
                        // tramo de la fila dentro de los tres bordes
                        let (mut lo, mut hi) = (xmin, xmax);
                        for (e, d) in [(e0, d0), (e1, d1), (1.0 - e0 - e1, -(d0 + d1))] {
                            if d.abs() < 1e-9 {
                                if e < -1e-4 {
                                    hi = -1.0;
                                }
                            } else if d > 0.0 {
                                lo = lo.max((-1e-4 - e) / d);
                            } else {
                                hi = hi.min((-1e-4 - e) / d);
                            }
                        }
                        if !(lo <= hi) {
                            continue;
                        }
                        let x0 = (lo - 0.5).ceil().max(0.0) as usize;
                        let x1 = ((hi - 0.5).floor() + 1.0).clamp(0.0, ANCHO as f32) as usize;
                        for x in x0..x1 {
                            let i = y * ANCHO + x;
                            if self.fb[i] != 0 {
                                continue;
                            }
                            if calada {
                                let px = x as f32 + 0.5;
                                let (w0, w1) = (e0 + d0 * px, e1 + d1 * px);
                                let w2 = 1.0 - w0 - w1;
                                let iw = w0 * a.iw + w1 * b.iw + w2 * c.iw;
                                let s = (w0 * a.s * a.iw + w1 * b.s * b.iw + w2 * c.s * c.iw) / iw;
                                let t = (w0 * a.t * a.iw + w1 * b.t * b.iw + w2 * c.t * c.iw) / iw;
                                if muestrear(mem, p, s, t).3 == 0 {
                                    continue;
                                }
                            }
                            self.fb[i] = CUBIERTO;
                            faltan[y] -= 1;
                            total -= 1;
                        }
                    }
                    if total == 0 {
                        return;
                    }
                }
            }
        }
    }

    pub fn renderizar(&mut self, mem: &MemTex, disp3dcnt: u32, clear_color: u32) {
        self.d3 = disp3dcnt;
        if self.esc > 1 {
            std::mem::swap(&mut self.fb, &mut self.fbh);
        }
        self.niebla_en = disp3dcnt & 0x80 != 0;
        let con_bordes = disp3dcnt & 0x30 != 0;
        let alfa_clear = (clear_color >> 16) & 31;
        let fondo = if alfa_clear > 0 {
            let r = (clear_color & 31) as u32;
            let g = ((clear_color >> 5) & 31) as u32;
            let b = ((clear_color >> 10) & 31) as u32;
            0xFF00_0000 | (b << 3 | b >> 2) << 16 | (g << 3 | g >> 2) << 8 | (r << 3 | r >> 2)
        } else {
            0
        };
        let mut fondo = fondo;
        if self.niebla_en && fondo != 0 && clear_color & 0x8000 != 0 && disp3dcnt & 0x40 == 0 {
            let d = densidad_niebla(&self.niebla_tab, self.niebla_desp, 32767.0, (disp3dcnt >> 8) & 15);
            let (fr, fg, fb_) = (self.niebla_col.0, self.niebla_col.1, self.niebla_col.2);
            let mz = |c: u32, f: u32| (c * (128 - d) + f * d) / 128;
            fondo = 0xFF00_0000 | mz((fondo >> 16) & 255, fb_) << 16 | mz((fondo >> 8) & 255, fg) << 8 | mz(fondo & 255, fr);
        }
        if self.malla.activa {
            let mut info = vec![0u32; 87];
            info[86] = self.por_w as u32;
            info[2] = fondo;
            info[3] = disp3dcnt;
            info[5] = self.niebla_col.0 | self.niebla_col.1 << 8 | self.niebla_col.2 << 16;
            info[6] = self.niebla_desp.to_bits();
            info[8..16].copy_from_slice(&self.borde_col);
            for i in 0..32 {
                let c = self.toon[i];
                info[16 + i] = c.0 as u32 | (c.1 as u32) << 8 | (c.2 as u32) << 16;
            }
            for i in 0..34 {
                info[48 + i] = self.niebla_tab[i] as u32;
            }
            for i in 0..3 {
                info[82 + i] = self.luz_ppal.0[i].to_bits();
            }
            let (r, g, b) = c555(self.luz_ppal.1 as u16);
            info[85] = r | g << 8 | b << 16;
            self.malla.exportar(&self.lista, mem, disp3dcnt & 1 != 0, info, mem.version);
        }
        if self.malla.activa && self.esc == 1 {
            if self.completo == 0 {
                self.cubrir(mem, fondo != 0, disp3dcnt & 1 != 0);
                self.regs_retenidos = (disp3dcnt, clear_color);
                std::mem::swap(&mut self.retenida, &mut self.lista);
                self.lista.vaciar();
                self.en_cobertura = true;
                return;
            }
            self.completo -= 1;
        }
        self.en_cobertura = false;
        for p in self.fb.iter_mut() {
            *p = fondo;
        }
        if con_bordes {
            self.eb.iter_mut().for_each(|v| *v = 0);
        }
        for z in self.zb.iter_mut() {
            *z = f32::INFINITY;
        }
        let lista = std::mem::take(&mut self.lista);
        self.hay_sombras = lista.p.iter().any(|p| (p.attr >> 4) & 3 == 3);
        self.limpiar_plantilla();
        if self.hay_sombras {
            self.ib.iter_mut().for_each(|v| *v = 0);
        }
        self.cache_pal.clear();
        let texturas = disp3dcnt & 1 != 0;
        // primero los opacos, luego los translúcidos (las sombras siempre en la segunda pasada, tras toda la geometría opaca)
        let mut previa_era_mascara = false;
        for pasada in 0..2 {
            for p in &lista.p {
                let alfa = (p.attr >> 16) & 31;
                let sombra = (p.attr >> 4) & 3 == 3;
                let mascara = sombra && (p.attr >> 24) & 63 == 0;
                if alfa == 0 && !mascara {
                    continue; // modo alambre: no se dibuja
                }
                let translucido = alfa < 31;
                if (pasada == 1) != (translucido || sombra) {
                    continue;
                }
                if mascara && !previa_era_mascara {
                    // una máscara nueva empieza con la plantilla limpia
                    self.limpiar_plantilla();
                }
                if sombra {
                    previa_era_mascara = mascara;
                }
                let v = lista.vertices(p);
                for i in 1..v.len() - 1 {
                    self.triangulo(&v[0], &v[i], &v[i + 1], p, mem, texturas, translucido);
                }
            }
        }
        self.retenida = lista; // por si hay que volver a dibujarla
        self.regs_retenidos = (disp3dcnt, clear_color);
        if con_bordes {
            self.pasada_bordes(disp3dcnt & 0x20 != 0, disp3dcnt & 0x10 != 0);
        }
        if self.esc > 1 {
            std::mem::swap(&mut self.fb, &mut self.fbh);
            self.reducir();
        }
    }

    /// Marca de bordes (color por grupo de polígono) y suavizado de bordes (mezcla con el vecino de detrás).
    fn pasada_bordes(&mut self, marcar: bool, suavizar: bool) {
        self.ed.clear();
        let (w, h) = (self.w, self.h);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let e = self.eb[i];
                if e & 0x80 == 0 {
                    continue;
                }
                let id = e & 63;
                let mut vecino: Option<usize> = None;
                let vs = [
                    if x > 0 { Some(i - 1) } else { None },
                    if x + 1 < w { Some(i + 1) } else { None },
                    if y > 0 { Some(i - w) } else { None },
                    if y + 1 < h { Some(i + w) } else { None },
                ];
                for n in vs.into_iter().flatten() {
                    let ne = self.eb[n];
                    let distinto = ne & 0x80 == 0 || ne & 63 != id;
                    if distinto && self.zb[i] <= self.zb[n] {
                        vecino = Some(n);
                        break;
                    }
                }
                let Some(n) = vecino else { continue };
                let orig = self.fb[i];
                let nuevo = if marcar {
                    let ec = self.borde_col[(id >> 3) as usize];
                    if suavizar {
                        let m = |a: u32, b: u32| (a + b) / 2;
                        0xFF00_0000 | m((orig >> 16) & 255, (ec >> 16) & 255) << 16 | m((orig >> 8) & 255, (ec >> 8) & 255) << 8 | m(orig & 255, ec & 255)
                    } else {
                        ec
                    }
                } else {
                    let vc = self.fb[n];
                    if vc == 0 {
                        continue; // detrás hay otra capa: no hay con qué mezclar
                    }
                    let m = |a: u32, b: u32| (a + b) / 2;
                    0xFF00_0000 | m((orig >> 16) & 255, (vc >> 16) & 255) << 16 | m((orig >> 8) & 255, (vc >> 8) & 255) << 8 | m(orig & 255, vc & 255)
                };
                self.ed.push((i as u32, nuevo));
            }
        }
        for k in 0..self.ed.len() {
            let (i, c) = self.ed[k];
            self.fb[i as usize] = c;
        }
    }

    /// Pone a cero la plantilla de sombras, solo en las filas que se tocaron.
    fn limpiar_plantilla(&mut self) {
        if !self.st_sucia {
            return;
        }
        let (a, b) = self.st_filas;
        if a <= b {
            self.st[a * self.w..(b + 1) * self.w].iter_mut().for_each(|v| *v = 0);
        }
        self.st_filas = (self.h, 0);
        self.st_sucia = false;
    }

    /// Prepara el muestreo rápido de la textura del polígono: datos contiguos y tabla de colores ya convertida.
    fn preparar_tex<'a>(&mut self, p: &Poligono, mem: &MemTex<'a>) -> Option<(&'a [u8], usize)> {
        let fmt = (p.tex >> 26) & 7;
        let ancho = 8usize << ((p.tex >> 20) & 7);
        let alto = 8usize << ((p.tex >> 23) & 7);
        let bytes = match fmt {
            1 | 4 | 6 => ancho * alto,
            2 => ancho * alto / 4,
            3 => ancho * alto / 2,
            _ => return None,
        };
        let base = (p.tex & 0xFFFF) * 8;
        let slot = mem.slot[((base >> 17) & 3) as usize];
        let off = (base & 0x1FFFF) as usize;
        if slot == u32::MAX || off + bytes > 0x20000 || slot as usize + 0x20000 > mem.vram.len() {
            return None;
        }
        let datos = &mem.vram[slot as usize + off..slot as usize + off + bytes];
        let (n, pb) = match fmt {
            1 => (32, p.pal * 16),
            2 => (4, p.pal * 8),
            3 => (16, p.pal * 16),
            4 => (256, p.pal * 16),
            _ => (8, p.pal * 16),
        };
        let clave = pb | fmt << 28;
        let i = match self.cache_pal.iter().position(|e| e.0 == clave) {
            Some(i) => i,
            None => {
                let mut t = [0u32; 256];
                for (k, e) in t.iter_mut().enumerate().take(n) {
                    let (r, g, b) = c555(mem.pal(pb + k as u32 * 2));
                    *e = r | g << 8 | b << 16;
                }
                self.cache_pal.push((clave, t));
                self.cache_pal.len() - 1
            }
        };
        Some((datos, i))
    }

    #[allow(clippy::too_many_arguments)]
    fn triangulo(&mut self, a: &Sv, b: &Sv, c: &Sv, p: &Poligono, mem: &MemTex, texturas: bool, translucido: bool) {
        let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
        if area.abs() < 1e-6 {
            return;
        }
        let xmin = a.x.min(b.x).min(c.x).floor().max(0.0) as i32;
        let xmax = a.x.max(b.x).max(c.x).ceil().min(self.w as f32 - 1.0) as i32;
        let ymin = a.y.min(b.y).min(c.y).floor().max(0.0) as i32;
        let ymax = a.y.max(b.y).max(c.y).ceil().min(self.h as f32 - 1.0) as i32;
        let alfa_poly = ((p.attr >> 16) & 31) as f32 / 31.0;
        let modo = (p.attr >> 4) & 3;
        let tfmt = (p.tex >> 26) & 7;
        let usa_tex = texturas && tfmt != 0;
        let decal_igual = p.attr & 0x4000 != 0;
        let id_poli = ((p.attr >> 24) & 63) as u8;
        let es_mascara = modo == 3 && id_poli == 0;
        let es_sombra = modo == 3 && id_poli != 0;
        let guarda_id = self.hay_sombras;
        let wv = self.w;
        let con_bordes = self.d3 & 0x30 != 0;
        let toon = modo == 2;
        let realce = self.d3 & 2 != 0;
        let niebla = self.niebla_en && p.attr & 0x8000 != 0 && self.d3 & 0x40 == 0;
        let desp_niebla = (self.d3 >> 8) & 15;
        let toon_tab = self.toon;
        let nb_tab = self.niebla_tab;
        let nb_desp = self.niebla_desp;
        let nb_col = self.niebla_col;
        let por_w = self.por_w;
        let escribe_z = !translucido || p.attr & 0x800 != 0;
        let inv = 1.0 / area;
        let rapida = if usa_tex { self.preparar_tex(p, mem) } else { None };
        // textura comprimida 4x4: datos e información contiguos
        let comp: Option<(&[u8], &[u8])> = if usa_tex && tfmt == 5 {
            let base = (p.tex & 0xFFFF) * 8;
            let nslot = (base >> 17) & 3;
            let slot = mem.slot[nslot as usize];
            // índices de paleta: siempre en la ranura 1 (mitad baja para la ranura 0, alta para la ranura 2)
            let slot_i = mem.slot[1];
            let extra = if nslot & 2 != 0 { 0x1_0000usize } else { 0 };
            let off = (base & 0x1FFFF) as usize;
            let bytes = ((8usize << ((p.tex >> 20) & 7)) * (8usize << ((p.tex >> 23) & 7))) / 4;
            if slot != u32::MAX && slot_i != u32::MAX && off + bytes <= 0x20000 && extra + off / 2 + bytes / 2 <= 0x20000 && slot as usize + 0x20000 <= mem.vram.len() && slot_i as usize + 0x20000 <= mem.vram.len() {
                let i0 = slot_i as usize + extra + off / 2;
                Some((&mem.vram[slot as usize + off..slot as usize + off + bytes], &mem.vram[i0..i0 + bytes / 2]))
            } else {
                None
            }
        } else {
            None
        };
        let tabla: [u32; 256] = match rapida {
            Some((_, i)) => self.cache_pal[i].1,
            None => [0; 256],
        };
        let t_ancho = 8i32 << ((p.tex >> 20) & 7);
        let t_alto = 8i32 << ((p.tex >> 23) & 7);
        let (rep_s, rep_t, esp_s, esp_t) = (p.tex & 0x10000 != 0, p.tex & 0x20000 != 0, p.tex & 0x40000 != 0, p.tex & 0x80000 != 0);
        let color0 = p.tex & 0x2000_0000 != 0;
        // pendientes de las funciones de borde respecto a px (para acotar el tramo de cada fila)
        let b0 = (b.y - c.y) * inv;
        let b1 = (c.y - a.y) * inv;
        let b2 = -(b0 + b1);
        // --- camino rápido: planos incrementales, sin divisiones por constante ni llamadas por píxel ---
        let color_cte = a.r == b.r && a.r == c.r && a.g == b.g && a.g == c.g && a.b == b.b && a.b == c.b;
        const K: f32 = 255.0 / 31.0;
        // atributos premultiplicados por 1/w, como diferencias respecto al vértice c
        let (ar, ag, ab_) = (a.r * a.iw * K, a.g * a.iw * K, a.b * a.iw * K);
        let (br, bg, bb_) = (b.r * b.iw * K, b.g * b.iw * K, b.b * b.iw * K);
        let (cr, cg, cb_) = (c.r * c.iw * K, c.g * c.iw * K, c.b * c.iw * K);
        let (as_, at_) = (a.s * a.iw, a.t * a.iw);
        let (bs_, bt_) = (b.s * b.iw, b.t * b.iw);
        let (cs_, ct_) = (c.s * c.iw, c.t * c.iw);
        let (dz0, dz1) = (a.z - c.z, b.z - c.z);
        let (dw0, dw1) = (a.iw - c.iw, b.iw - c.iw);
        let envolver = |u: i32, tam: i32, rep: bool, esp: bool| -> i32 {
            if rep {
                if esp {
                    let m = u & (tam * 2 - 1);
                    if m >= tam { tam * 2 - 1 - m } else { m }
                } else {
                    u & (tam - 1)
                }
            } else if u < 0 {
                0
            } else if u >= tam {
                tam - 1
            } else {
                u
            }
        };
        let piso = |v: f32| -> i32 {
            let i = v as i32;
            if (i as f32) > v { i - 1 } else { i }
        };
        let inv255 = 1.0 / 255.0;
        let inv31 = 1.0 / 31.0;
        let (crc, cgc, cbc) = (a.r * K, a.g * K, a.b * K);
        for y in ymin..=ymax {
            let py = y as f32 + 0.5;
            let a0 = (b.x * (c.y - py) - c.x * (b.y - py)) * inv;
            let a1 = (c.x * (a.y - py) - a.x * (c.y - py)) * inv;
            let a2 = 1.0 - a0 - a1;
            let (mut lo, mut hi) = (xmin as f32, xmax as f32 + 1.0);
            let mut vacia = false;
            for (aa, bb) in [(a0, b0), (a1, b1), (a2, b2)] {
                if bb.abs() < 1e-9 {
                    if aa < -0.01 {
                        vacia = true;
                    }
                } else {
                    let x0 = (-1e-4 - aa) / bb;
                    if bb > 0.0 {
                        lo = lo.max(x0 - 2.0);
                    } else {
                        hi = hi.min(x0 + 2.0);
                    }
                }
            }
            if vacia || !(lo <= hi) {
                continue;
            }
            let xi = ((lo - 0.5).floor() as i32).max(xmin);
            let xf = ((hi - 0.5).ceil() as i32).min(xmax);
            if xi > xf {
                continue;
            }
            let fila = y as usize * wv;
            let zb_f = &mut self.zb[fila..fila + wv];
            let fb_f = &mut self.fb[fila..fila + wv];
            let st_f = &mut self.st[fila..fila + wv];
            let ib_f = &mut self.ib[fila..fila + wv];
            let eb_f = &mut self.eb[fila..fila + wv];
            for x in xi..=xf {
                let px = x as f32 + 0.5;
                let w0 = a0 + b0 * px;
                let w1 = a1 + b1 * px;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                    continue;
                }
                let z = c.z + w0 * dz0 + w1 * dz1;
                let i = x as usize;
                let zb = zb_f[i];
                let pasa = if decal_igual { z <= zb + 0.0005 } else { z < zb };
                if es_mascara {
                    // máscara de sombra: no se dibuja; marca la plantilla donde queda detrás de la geometría
                    if !pasa {
                        st_f[x as usize] = 1;
                        self.st_sucia = true;
                        if (y as usize) < self.st_filas.0 {
                            self.st_filas.0 = y as usize;
                        }
                        if (y as usize) > self.st_filas.1 {
                            self.st_filas.1 = y as usize;
                        }
                    }
                    continue;
                }
                if !pasa {
                    continue;
                }
                if es_sombra {
                    // la sombra solo se pinta donde la máscara marcó y no sobre el propio objeto que la proyecta
                    if st_f[x as usize] == 0 || ib_f[x as usize] == id_poli {
                        continue;
                    }
                    st_f[x as usize] = 0;
                }
                let iw = c.iw + w0 * dw0 + w1 * dw1;
                if iw <= 0.0 {
                    continue;
                }
                let k = 1.0 / iw;
                let (q0, q1, q2) = (w0 * k, w1 * k, w2 * k);
                let (mut r, mut g, mut bl) = if color_cte { (crc, cgc, cbc) } else { (q0 * ar + q1 * br + q2 * cr, q0 * ag + q1 * bg + q2 * cg, q0 * ab_ + q1 * bb_ + q2 * cb_) };
                let mut alfa = alfa_poly;
                let mut suma = (0.0f32, 0.0f32, 0.0f32);
                if toon {
                    let ti = ((r * (31.0 / 255.0)) as usize).min(31);
                    let tc = toon_tab[ti];
                    if realce {
                        g = r;
                        bl = r;
                        suma = tc;
                    } else {
                        r = tc.0;
                        g = tc.1;
                        bl = tc.2;
                    }
                }
                if usa_tex {
                    let s = q0 * as_ + q1 * bs_ + q2 * cs_;
                    let t = q0 * at_ + q1 * bt_ + q2 * ct_;
                    let u = envolver(piso(s), t_ancho, rep_s, esp_s) as usize;
                    let v = envolver(piso(t), t_alto, rep_t, esp_t) as usize;
                    let (tr, tg, tb, ta) = match rapida {
                        Some((datos, _)) => {
                            let n = v * t_ancho as usize + u;
                            let (idx, al) = match tfmt {
                                1 => {
                                    let bb = datos[n];
                                    let al = (bb >> 5) as u32;
                                    ((bb & 31) as usize, (al * 4 + al / 2).min(31))
                                }
                                2 => {
                                    let ix = ((datos[n / 4] >> ((n & 3) * 2)) & 3) as usize;
                                    (ix, if color0 && ix == 0 { 0 } else { 31 })
                                }
                                3 => {
                                    let ix = ((datos[n / 2] >> ((n & 1) * 4)) & 15) as usize;
                                    (ix, if color0 && ix == 0 { 0 } else { 31 })
                                }
                                4 => {
                                    let ix = datos[n] as usize;
                                    (ix, if color0 && ix == 0 { 0 } else { 31 })
                                }
                                _ => {
                                    let bb = datos[n];
                                    ((bb & 7) as usize, (bb >> 3) as u32)
                                }
                            };
                            let cc = tabla[idx];
                            (cc & 255, (cc >> 8) & 255, cc >> 16, al)
                        }
                        None => match comp {
                            Some((datos, info_m)) => {
                                let bloque = (v / 4) * (t_ancho as usize / 4) + u / 4;
                                let fila = datos[bloque * 4 + (v & 3)];
                                let ci = ((fila >> ((u & 3) * 2)) & 3) as u32;
                                let info = info_m[bloque * 2] as u32 | (info_m[bloque * 2 + 1] as u32) << 8;
                                let pb = p.pal * 16 + (info & 0x3FFF) * 4;
                                let col = |i: u32| c555(mem.pal(pb + i * 2));
                                let mezcla = |a: (u32, u32, u32), b: (u32, u32, u32), pa: u32, pb_: u32| ((a.0 * pa + b.0 * pb_) / 8, (a.1 * pa + b.1 * pb_) / 8, (a.2 * pa + b.2 * pb_) / 8);
                                let (rgb, al) = match (info >> 14, ci) {
                                    (0, 0..=2) => (col(ci), 31),
                                    (0, _) => ((0, 0, 0), 0),
                                    (1, 0) | (1, 1) => (col(ci), 31),
                                    (1, 2) => (mezcla(col(0), col(1), 4, 4), 31),
                                    (1, _) => ((0, 0, 0), 0),
                                    (2, _) => (col(ci), 31),
                                    (_, 0) | (_, 1) => (col(ci), 31),
                                    (_, 2) => (mezcla(col(0), col(1), 5, 3), 31),
                                    _ => (mezcla(col(0), col(1), 3, 5), 31),
                                };
                                (rgb.0, rgb.1, rgb.2, al)
                            }
                            None => muestrear(mem, p, s, t),
                        },
                    };
                    if ta == 0 {
                        continue;
                    }
                    if modo == 1 {
                        let taf = ta as f32 * inv31;
                        r = tr as f32 * taf + r * (1.0 - taf);
                        g = tg as f32 * taf + g * (1.0 - taf);
                        bl = tb as f32 * taf + bl * (1.0 - taf);
                    } else {
                        r = tr as f32 * r * inv255;
                        g = tg as f32 * g * inv255;
                        bl = tb as f32 * bl * inv255;
                        if ta != 31 {
                            alfa *= ta as f32 * inv31;
                        }
                    }
                }
                let conv = |v: f32| -> u32 { if v >= 255.0 { 255 } else if v > 0.0 { unsafe { v.to_int_unchecked::<i32>() as u32 } } else { 0 } };
                let (mut r, mut g, mut bl) = (conv(r + suma.0), conv(g + suma.1), conv(bl + suma.2));
                if niebla {
                    // profundidad de 15 bits: z de -1 a 1, o w con 3 bits de fracción
                    let d15 = if por_w { k * 8.0 } else { (z + 1.0) * 0.5 * 32767.0 }.clamp(0.0, 32767.0);
                    let d = densidad_niebla(&nb_tab, nb_desp, d15, desp_niebla);
                    let (fr, fg, fb_) = (nb_col.0, nb_col.1, nb_col.2);
                    r = (r * (128 - d) + fr * d) / 128;
                    g = (g * (128 - d) + fg * d) / 128;
                    bl = (bl * (128 - d) + fb_ * d) / 128;
                }
                let dst = fb_f[i];
                let out = if alfa < 0.99 && dst != 0 {
                    let mez = |s: u32, d: u32| (s as f32 * alfa + d as f32 * (1.0 - alfa)) as u32;
                    0xFF00_0000 | mez(bl, (dst >> 16) & 255) << 16 | mez(g, (dst >> 8) & 255) << 8 | mez(r, dst & 255)
                } else {
                    0xFF00_0000 | bl << 16 | g << 8 | r
                };
                fb_f[i] = out;
                if guarda_id {
                    ib_f[i] = id_poli;
                }
                if con_bordes && alfa >= 0.99 {
                    eb_f[i] = 0x80 | id_poli;
                }
                if escribe_z {
                    zb_f[i] = z;
                }
            }
        }
    }
}

/// Densidad de niebla (0..128) para una profundidad de 15 bits.
#[inline]
fn densidad_niebla(tab: &[u8; 34], desp: f32, d15: f32, desplaza: u32) -> u32 {
    if d15 < desp {
        return tab[0] as u32;
    }
    let paso = (0x400u32 >> desplaza.min(10)).max(1) as f32;
    let pos = (d15 - desp) / paso;
    if pos >= 32.0 {
        let t = tab[33] as u32;
        return if t >= 127 { 128 } else { t };
    }
    let i = pos as usize;
    let fr = pos - i as f32;
    let d = (tab[i] as f32 * (1.0 - fr) + tab[i + 1] as f32 * fr) as u32;
    if d >= 127 { 128 } else { d }
}

fn m43(p: &[u32]) -> Mat {
    let mut m = identidad();
    for c in 0..4 {
        for f in 0..3 {
            m[c * 4 + f] = fx(p[c * 3 + f]);
        }
    }
    m
}

/// Recorta el polígono contra el semiespacio `d(v) >= 0`.
fn recortar(poli: &[Cv], d: impl Fn(&Cv) -> f32) -> Vec<Cv> {
    let mut sal = Vec::with_capacity(poli.len() + 2);
    for i in 0..poli.len() {
        let a = poli[i];
        let b = poli[(i + 1) % poli.len()];
        let (da, db) = (d(&a), d(&b));
        if da >= 0.0 {
            sal.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            let t = da / (da - db);
            let l = |x: f32, y: f32| x + (y - x) * t;
            sal.push(Cv { x: l(a.x, b.x), y: l(a.y, b.y), z: l(a.z, b.z), w: l(a.w, b.w), r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), s: l(a.s, b.s), t: l(a.t, b.t), n: [l(a.n[0], b.n[0]), l(a.n[1], b.n[1]), l(a.n[2], b.n[2])] });
        }
    }
    sal
}

fn c555(c: u16) -> (u32, u32, u32) {
    let r = (c & 31) as u32;
    let g = ((c >> 5) & 31) as u32;
    let b = ((c >> 10) & 31) as u32;
    (r << 3 | r >> 2, g << 3 | g >> 2, b << 3 | b >> 2)
}

/// Devuelve (R, G, B, alfa 0..31) del texel en (s, t) (en texeles).
pub fn muestrear(mem: &MemTex, p: &Poligono, s: f32, t: f32) -> (u32, u32, u32, u32) {
    let ancho = 8i32 << ((p.tex >> 20) & 7);
    let alto = 8i32 << ((p.tex >> 23) & 7);
    let u = ajustar(s.floor() as i32, ancho, p.tex & 0x10000 != 0, p.tex & 0x40000 != 0);
    let v = ajustar(t.floor() as i32, alto, p.tex & 0x20000 != 0, p.tex & 0x80000 != 0);
    let base = (p.tex & 0xFFFF) * 8;
    let fmt = (p.tex >> 26) & 7;
    let color0 = p.tex & 0x2000_0000 != 0;
    let n = (v * ancho + u) as u32;
    match fmt {
        1 => {
            let b = mem.byte(base + n);
            let c = mem.pal(p.pal * 16 + (b & 31) as u32 * 2);
            let a = (b >> 5) as u32;
            let (r, g, bl) = c555(c);
            (r, g, bl, (a * 4 + a / 2).min(31))
        }
        2 => {
            let b = mem.byte(base + n / 4);
            let i = ((b >> ((n & 3) * 2)) & 3) as u32;
            let (r, g, bl) = c555(mem.pal(p.pal * 8 + i * 2));
            (r, g, bl, if color0 && i == 0 { 0 } else { 31 })
        }
        3 => {
            let b = mem.byte(base + n / 2);
            let i = ((b >> ((n & 1) * 4)) & 15) as u32;
            let (r, g, bl) = c555(mem.pal(p.pal * 16 + i * 2));
            (r, g, bl, if color0 && i == 0 { 0 } else { 31 })
        }
        4 => {
            let i = mem.byte(base + n) as u32;
            let (r, g, bl) = c555(mem.pal(p.pal * 16 + i * 2));
            (r, g, bl, if color0 && i == 0 { 0 } else { 31 })
        }
        5 => {
            let bloques_fila = (ancho / 4) as u32;
            let bloque = (v as u32 / 4) * bloques_fila + (u as u32 / 4);
            let dir = base + bloque * 4;
            let fila = mem.byte(dir + (v as u32 & 3));
            let c = ((fila >> ((u as u32 & 3) * 2)) & 3) as u32;
            let dentro = dir & 0x1FFFF;
            // los índices de paleta viven siempre en la ranura 1: la mitad baja para texeles de la ranura 0 y la alta (0x10000) para la ranura 2
            let info_dir = (1 << 17) | if (dir >> 17) & 2 != 0 { 0x1_0000 } else { 0 } | (dentro >> 1);
            let info = mem.media(info_dir);
            let modo = info >> 14;
            let pb = p.pal * 16 + (info & 0x3FFF) as u32 * 4;
            let col = |i: u32| c555(mem.pal(pb + i * 2));
            let mezcla = |a: (u32, u32, u32), b: (u32, u32, u32), pa: u32, pb_: u32| ((a.0 * pa + b.0 * pb_) / 8, (a.1 * pa + b.1 * pb_) / 8, (a.2 * pa + b.2 * pb_) / 8);
            let (rgb, alfa) = match (modo, c) {
                (0, 0..=2) => (col(c), 31),
                (0, _) => ((0, 0, 0), 0),
                (1, 0) | (1, 1) => (col(c), 31),
                (1, 2) => (mezcla(col(0), col(1), 4, 4), 31),
                (1, _) => ((0, 0, 0), 0),
                (2, _) => (col(c), 31),
                (_, 0) | (_, 1) => (col(c), 31),
                (_, 2) => (mezcla(col(0), col(1), 5, 3), 31),
                _ => (mezcla(col(0), col(1), 3, 5), 31),
            };
            (rgb.0, rgb.1, rgb.2, alfa)
        }
        6 => {
            let b = mem.byte(base + n);
            let (r, g, bl) = c555(mem.pal(p.pal * 16 + (b & 7) as u32 * 2));
            (r, g, bl, (b >> 3) as u32)
        }
        7 => {
            let c = mem.media(base + n * 2);
            let (r, g, bl) = c555(c);
            (r, g, bl, if c & 0x8000 != 0 { 31 } else { 0 })
        }
        _ => (0, 0, 0, 0),
    }
}

fn ajustar(u: i32, tam: i32, repetir: bool, espejo: bool) -> i32 {
    if repetir {
        if espejo {
            let m = u.rem_euclid(tam * 2);
            if m >= tam { tam * 2 - 1 - m } else { m }
        } else {
            u.rem_euclid(tam)
        }
    } else {
        u.clamp(0, tam - 1)
    }
}

crate::campos!(Cv { x, y, z, w, r, g, b, s, t, n });
crate::campos!(Sv { x, y, z, iw, r, g, b, s, t, n });
crate::campos!(Poligono { ini, n, attr, tex, pal });
crate::campos!(Lista { p, v });
crate::campos!(Gx {
    cmds, ncmd, icmd, params, dir_params, dir_cmd, modo, proy, pos, vec, tex, pila_proy, pila_pos, pila_tex, sp, color, nrm, luz_ppal, s, t, s_juego, t_juego,
    attr_pend, attr, tex_param, pal_base, viewport, dif, amb, spe, emi, luz_dir, luz_col, brillo, brillo_usa, tipo, en_begin, vx, cola, n_verts,
    lista, lista_swap, swap_listo, caja_ok, swap_pendiente, swap_param, por_w, retenida,
});
