//! Generador de código: traduce a WebAssembly los tramos de ARM y THUMB que el juego repite mucho.
//!
//! Una *traza* empieza en el destino de un salto y sigue el camino más probable: atraviesa los saltos fijos y las llamadas, y cuando
//! un salto condicional se toma, sale por el costado. Mientras corre, los registros viven en variables locales de WebAssembly;
//! al salir vuelven a `Cpu`. El resultado es exactamente el del intérprete, incluida la cuenta de instrucciones, de la que
//! depende el reparto de turnos entre procesadores:
//! - una traza solo corre si cabe entera en lo que queda del turno;
//! - tras tocar un registro de hardware sale enseguida, porque puede haber una interrupción que atender;
//! - lo que no sabe traducir termina la traza y lo ejecuta el intérprete.
//!
//! El módulo no compila nada por sí mismo: arma los bytes y el navegador los convierte en código de máquina (ver `web.rs`).

use crate::sistema::Sistema;
use crate::{Bus, Cpu};
use std::collections::HashMap;
use std::mem::offset_of;

/// Un tramo se traduce si se visita `UMBRAL` veces dentro de una época. Traducir cuesta: solo conviene lo que se repite mucho ahora.
const UMBRAL: u16 = 500;
const CUADROS_EPOCA: u32 = 32;
/// Las traducciones van en tandas: cada módulo nuevo tiene un costo fijo para el navegador.
const TANDA: usize = 256;
const CUADROS_TANDA: u32 = 16;
/// Una traza termina al llegar a `LARGO` instrucciones o al pasar `DESVIOS` saltos condicionales: más allá casi nunca se llega,
/// y el código que no se usa también cuesta.
const LARGO: u32 = 48;
const DESVIOS: u32 = 4;
const ENTRADAS: usize = 1 << 15;
const MAX_TRAZAS: usize = 30_000;

/// Estados de `Entrada::fun`; de ahí en adelante es la posición de la función en la tabla del módulo.
const CONTANDO: u32 = 0;
const PEDIDA: u32 = 1;
const INTERPRETAR: u32 = 2;

#[derive(Clone, Copy)]
struct Entrada {
    /// dirección, con el bit 0 en 1 si es THUMB
    clave: u32,
    fun: u32,
    max: u16,
    veces: u16,
    epoca: u32,
}
const VACIA: Entrada = Entrada { clave: u32::MAX, fun: CONTANDO, max: 0, veces: 0, epoca: 0 };

struct Traza {
    proc: usize,
    clave: u32,
    fun: u32,
    max: u16,
    viva: bool,
    /// el navegador ya puso la función en la tabla
    lista: bool,
    /// páginas de código que atraviesa: (número de página, dirección en memoria)
    paginas: Vec<(u32, usize)>,
    /// líneas de 64 bytes que ocupa: (página de código, línea)
    lineas: Vec<(u16, u8)>,
}

/// Página de 16 KB con código traducido. Las escrituras en ella pasan por `Sistema::escribir_codigo`.
struct Pagina {
    lineas: [u64; 4],
    trazas: Vec<u32>,
}

pub enum Buscada {
    Correr { fun: u32, max: u32 },
    Interpretar,
    Nada,
}

#[derive(Default)]
pub struct Jit {
    pub activo: bool,
    /// en pausa se conservan las trazas pero no se usan: sirve para comparar tiempos sin perder lo traducido
    pub en_pausa: bool,
    /// lo levanta un acceso que obliga a salir de la traza (registro de hardware o código modificado)
    pub salir: bool,
    entradas: [Vec<Entrada>; 2],
    trazas: Vec<Traza>,
    cola: Vec<(usize, u32)>,
    paginas: Vec<Pagina>,
    pagina_de: HashMap<usize, u16>,
    /// por procesador y página del mapa: página de código + 1, o 0
    pub codigo_en: [Vec<u16>; 2],
    /// hay un módulo compilándose en el navegador, con estas trazas; `serie` lo identifica
    compilando: bool,
    pub serie: u32,
    en_camino: Vec<u32>,
    pub modulo: Vec<u8>,
    pub hechas: u32,
    epoca: u32,
    cuadros: u32,
    desde_tanda: u32,
    /// primera posición libre de la tabla de funciones
    pub libre: u32,
}

#[inline(always)]
fn indice(clave: u32) -> usize {
    ((clave >> 1) ^ (clave >> 15)) as usize & (ENTRADAS - 1)
}

impl Jit {
    pub fn nuevo() -> Jit {
        Jit { codigo_en: [vec![0; crate::sistema::PAGINAS], vec![0; crate::sistema::PAGINAS]], ..Jit::default() }
    }

    /// Qué hacer con el tramo que empieza en `clave`. De paso cuenta las visitas y pide la traducción de los más usados.
    #[inline(always)]
    pub fn buscar(&mut self, proc: usize, clave: u32) -> Buscada {
        let e = &mut self.entradas[proc][indice(clave)];
        if e.clave != clave {
            *e = Entrada { clave, epoca: self.epoca, ..VACIA };
            return Buscada::Nada;
        }
        match e.fun {
            CONTANDO => {
                if e.epoca != self.epoca {
                    e.epoca = self.epoca;
                    e.veces = 0;
                }
                e.veces += 1;
                if e.veces >= UMBRAL {
                    e.fun = PEDIDA;
                    self.cola.push((proc, clave));
                }
                Buscada::Nada
            }
            PEDIDA => Buscada::Nada,
            INTERPRETAR => Buscada::Interpretar,
            fun => Buscada::Correr { fun, max: e.max as u32 },
        }
    }

    pub fn fin_de_cuadro(&mut self) {
        self.desde_tanda += 1;
        self.cuadros += 1;
        if self.cuadros % CUADROS_EPOCA == 0 {
            self.epoca += 1;
        }
    }

    /// Hasta qué posición de la tabla llegaría la próxima tanda, o 0 si todavía no toca (o el navegador sigue con la anterior).
    pub fn pide_tabla(&self) -> u32 {
        let n = self.cola.len();
        if n == 0 || self.compilando || (n < TANDA && self.desde_tanda < CUADROS_TANDA) { 0 } else { self.libre + n.min(TANDA) as u32 }
    }

    /// Se escribió en una página con código: descarta las trazas que ocupaban esa línea.
    fn tocar(&mut self, pagina: u16, linea: u8) {
        let p = &mut self.paginas[pagina as usize];
        let (i, bit) = ((linea >> 6) as usize, 1u64 << (linea & 63));
        if p.lineas[i] & bit == 0 {
            return;
        }
        p.lineas[i] &= !bit;
        let trazas = &mut self.trazas;
        let entradas = &mut self.entradas;
        let mut alguna = false;
        p.trazas.retain(|&t| {
            let z = &mut trazas[t as usize];
            if z.viva && z.lineas.contains(&(pagina, linea)) {
                z.viva = false;
                alguna = true;
                let e = &mut entradas[z.proc][indice(z.clave)];
                if e.clave == z.clave {
                    *e = VACIA;
                }
            }
            z.viva
        });
        self.salir |= alguna;
    }
}

impl Sistema {
    /// `libre`: primera posición de la tabla de funciones que se puede usar.
    pub fn jit_activar(&mut self, si: bool, libre: u32) {
        let serie = self.jit.serie;
        self.jit = Jit::nuevo();
        self.jit.libre = libre;
        self.jit.serie = serie;
        self.jit.activo = si;
        if si {
            self.jit.entradas = [vec![VACIA; ENTRADAS], vec![VACIA; ENTRADAS]];
        }
        self.remapear_mem();
    }

    /// Escritura en una página que tiene código traducido.
    pub fn escribir_codigo(&mut self, proc: usize, a: u32, datos: &[u8]) {
        let k = (a >> 14) as usize;
        let m = if proc == 0 { self.pag9[k] } else { self.pag7l[k] };
        let o = (a & 0x3FFF) as usize;
        for (i, d) in datos.iter().enumerate() {
            unsafe { *((m + o + i) as *mut u8) = *d };
        }
        self.jit.tocar(self.jit.codigo_en[proc][k] - 1, (o >> 6) as u8);
    }

    /// Tras rearmar el mapa de memoria: desvía las escrituras a páginas con código y deja a mano solo las trazas que siguen donde estaban.
    pub fn jit_remapear(&mut self) {
        if !self.jit.activo {
            return;
        }
        for k in 0..crate::sistema::PAGINAS {
            for proc in 0..2 {
                let m = if proc == 0 { self.pag9[k] } else { self.pag7l[k] };
                // la página 0 del ARM7 es su BIOS: no se escribe
                let p = if proc == 1 && k == 0 { 0 } else { self.jit.pagina_de.get(&m).map_or(0, |p| p + 1) };
                self.jit.codigo_en[proc][k] = p;
                if p != 0 {
                    if proc == 0 { self.pag9e[k] = 0 } else { self.pag7e[k] = 0 }
                }
            }
        }
        for e in self.jit.entradas.iter_mut().flatten() {
            if e.fun != PEDIDA {
                *e = VACIA;
            }
        }
        for t in &self.jit.trazas {
            let mapa = if t.proc == 0 { &self.pag9 } else { &self.pag7l };
            if t.viva && t.lista && t.paginas.iter().all(|&(k, m)| mapa[k as usize] == m) {
                self.jit.entradas[t.proc][indice(t.clave)] = Entrada { clave: t.clave, fun: t.fun, max: t.max, veces: 0, epoca: 0 };
            }
        }
    }

    /// Página de código para la dirección de memoria `m`; la primera vez, desvía las escrituras que llegan a ella.
    fn pagina_codigo(&mut self, m: usize) -> u16 {
        if let Some(&p) = self.jit.pagina_de.get(&m) {
            return p;
        }
        let p = self.jit.paginas.len() as u16;
        self.jit.paginas.push(Pagina { lineas: [0; 4], trazas: Vec::new() });
        self.jit.pagina_de.insert(m, p);
        for k in 0..crate::sistema::PAGINAS {
            if self.pag9[k] == m {
                self.jit.codigo_en[0][k] = p + 1;
                self.pag9e[k] = 0;
            }
            if self.pag7l[k] == m && k != 0 {
                self.jit.codigo_en[1][k] = p + 1;
                self.pag7e[k] = 0;
            }
        }
        p
    }

    /// Traduce lo pendiente y arma el módulo, con sus funciones a partir de la primera posición libre de la tabla.
    pub fn jit_armar(&mut self) {
        let base = self.jit.libre;
        self.jit.desde_tanda = 0;
        if self.jit.trazas.len() > MAX_TRAZAS {
            self.jit_activar(true, base);
        }
        let n = self.jit.cola.len().min(TANDA);
        let pedidas: Vec<_> = self.jit.cola.drain(..n).collect();
        let mut cuerpos = Vec::with_capacity(n);
        for (proc, clave) in pedidas {
            let e = &mut self.jit.entradas[proc][indice(clave)];
            let vigente = e.clave == clave && e.fun == PEDIDA;
            let Some(t) = Traductor::traducir(self, proc, clave) else {
                if vigente {
                    self.jit.entradas[proc][indice(clave)].fun = INTERPRETAR;
                }
                continue;
            };
            let id = self.jit.trazas.len() as u32;
            let mut lineas = Vec::new();
            for &a in &t.direcciones {
                let mapa = if proc == 0 { &self.pag9 } else { &self.pag7l };
                let p = self.pagina_codigo(mapa[(a >> 14) as usize]);
                let l = (p, ((a & 0x3FFF) >> 6) as u8);
                if !lineas.contains(&l) {
                    lineas.push(l);
                    let g = &mut self.jit.paginas[p as usize];
                    g.lineas[(l.1 >> 6) as usize] |= 1 << (l.1 & 63);
                    if g.trazas.last() != Some(&id) {
                        g.trazas.push(id);
                    }
                }
            }
            let mapa = if proc == 0 { &self.pag9 } else { &self.pag7l };
            let mut paginas: Vec<(u32, usize)> = t.direcciones.iter().map(|a| (a >> 14, mapa[(a >> 14) as usize])).collect();
            paginas.dedup();
            let fun = base + cuerpos.len() as u32;
            self.jit.trazas.push(Traza { proc, clave, fun, max: t.k as u16, viva: true, lista: false, paginas, lineas });
            self.jit.en_camino.push(id);
            cuerpos.push(t.cuerpo());
        }
        self.jit.libre += cuerpos.len() as u32;
        let mut accesos = Vec::with_capacity(12);
        for (l, e) in [(&self.pag9, &self.pag9e), (&self.pag7l, &self.pag7e)] {
            for i in 0..6 {
                let tabla = if i < 3 { l } else { e };
                accesos.push(acceso(accesos.len() as u32, tabla.as_ptr() as usize as u32));
            }
        }
        self.jit.compilando = true;
        self.jit.serie += 1;
        self.jit.modulo = modulo(base, &accesos, &cuerpos);
    }

    /// El navegador terminó de compilar: las trazas que siguen vigentes entran en uso.
    /// Un módulo pedido antes de cargar un estado o de reiniciar llega tarde y se ignora.
    pub fn jit_listo(&mut self, serie: u32) {
        if serie != self.jit.serie || !self.jit.compilando {
            return;
        }
        self.jit.compilando = false;
        for id in std::mem::take(&mut self.jit.en_camino) {
            let t = &mut self.jit.trazas[id as usize];
            t.lista = true;
            let mapa = if t.proc == 0 { &self.pag9 } else { &self.pag7l };
            if t.viva && t.paginas.iter().all(|&(k, m)| mapa[k as usize] == m) {
                self.jit.entradas[t.proc][indice(t.clave)] = Entrada { clave: t.clave, fun: t.fun, max: t.max, veces: 0, epoca: 0 };
                self.jit.hechas += 1;
            }
        }
    }
}

// ---------------------------------------------------------------- WebAssembly
/// Códigos de operación que se usan (especificación de WebAssembly, sección 5.4).
mod w {
    pub const BLOQUE: u8 = 0x02;
    pub const LAZO: u8 = 0x03;
    pub const SI: u8 = 0x04;
    pub const SINO: u8 = 0x05;
    pub const FIN: u8 = 0x0B;
    pub const IR: u8 = 0x0C;
    pub const IR_SI: u8 = 0x0D;
    pub const LLAMAR: u8 = 0x10;
    pub const VOLVER: u8 = 0x0F;
    pub const GLOBAL: u8 = 0x23;
    pub const A_GLOBAL: u8 = 0x24;
    pub const ELEGIR: u8 = 0x1B;
    pub const LEER: u8 = 0x20;
    pub const PONER: u8 = 0x21;
    pub const DEJAR: u8 = 0x22;
    pub const CARGA32: u8 = 0x28;
    pub const CARGA64: u8 = 0x29;
    pub const CARGA8: u8 = 0x2D;
    pub const CARGA16: u8 = 0x2F;
    pub const GUARDA32: u8 = 0x36;
    pub const GUARDA64: u8 = 0x37;
    pub const GUARDA8: u8 = 0x3A;
    pub const GUARDA16: u8 = 0x3B;
    pub const NUM: u8 = 0x41;
    pub const NUM64: u8 = 0x42;
    pub const CERO: u8 = 0x45;
    pub const DISTINTO: u8 = 0x47;
    pub const MENOR_S: u8 = 0x48;
    pub const MENOR_U: u8 = 0x49;
    pub const MAYORIG_S: u8 = 0x4E;
    pub const MAYORIG_U: u8 = 0x4F;
    pub const CEROS: u8 = 0x67;
    pub const SUMA: u8 = 0x6A;
    pub const RESTA: u8 = 0x6B;
    pub const POR: u8 = 0x6C;
    pub const Y: u8 = 0x71;
    pub const O: u8 = 0x72;
    pub const OX: u8 = 0x73;
    pub const IZQ: u8 = 0x74;
    pub const DER_S: u8 = 0x75;
    pub const DER_U: u8 = 0x76;
    pub const ROTAR: u8 = 0x78;
    pub const SUMA64: u8 = 0x7C;
    pub const POR64: u8 = 0x7E;
    pub const O64: u8 = 0x84;
    pub const IZQ64: u8 = 0x86;
    pub const DER_S64: u8 = 0x87;
    pub const DER_U64: u8 = 0x88;
    pub const A32: u8 = 0xA7;
    pub const A64_S: u8 = 0xAC;
    pub const A64_U: u8 = 0xAD;
    pub const EXT8: u8 = 0xC0;
    pub const EXT16: u8 = 0xC1;
    pub const VACIO: u8 = 0x40;
    pub const I32: u8 = 0x7F;
    pub const I64: u8 = 0x7E;
}

fn leb(v: &mut Vec<u8>, mut n: u32) {
    while n >= 0x80 {
        v.push(n as u8 | 0x80);
        n >>= 7;
    }
    v.push(n as u8);
}
fn leb_s(v: &mut Vec<u8>, mut n: i64) {
    loop {
        let b = n as u8 & 0x7F;
        n >>= 7;
        if (n == 0 && b & 0x40 == 0) || (n == -1 && b & 0x40 != 0) {
            v.push(b);
            return;
        }
        v.push(b | 0x80);
    }
}

/// Funciones del motor que usan las trazas, en el orden en que se importan: 6 por procesador.
const AYUDAS: [&str; 12] = [
    "jit9_leer8", "jit9_leer16", "jit9_leer32", "jit9_escribir8", "jit9_escribir16", "jit9_escribir32",
    "jit7_leer8", "jit7_leer16", "jit7_leer32", "jit7_escribir8", "jit7_escribir16", "jit7_escribir32",
];

/// Módulo con las trazas `cuerpos`, más las 12 funciones de acceso a memoria que comparten (en el mismo orden que `AYUDAS`).
fn modulo(base: u32, accesos: &[Vec<u8>], cuerpos: &[Vec<u8>]) -> Vec<u8> {
    let mut m = b"\0asm\x01\0\0\0".to_vec();
    let mut seccion = |id: u8, c: Vec<u8>| {
        m.push(id);
        leb(&mut m, c.len() as u32);
        m.extend(c);
    };
    let texto = |v: &mut Vec<u8>, s: &str| {
        leb(v, s.len() as u32);
        v.extend(s.bytes());
    };
    let n = cuerpos.len() as u32;
    // tipos: 0 = traza (sistema, cpu, quedan) → hechas; 1 = leer; 2 = escribir
    seccion(1, vec![3, 0x60, 3, w::I32, w::I32, w::I32, 1, w::I32, 0x60, 2, w::I32, w::I32, 1, w::I32, 0x60, 3, w::I32, w::I32, w::I32, 0]);
    let mut c = vec![AYUDAS.len() as u8 + 2];
    for (i, a) in AYUDAS.iter().enumerate() {
        texto(&mut c, "e");
        texto(&mut c, a);
        c.extend([0, if i % 6 < 3 { 1 } else { 2 }]);
    }
    texto(&mut c, "e");
    texto(&mut c, "memory");
    c.extend([2, 0, 1]);
    texto(&mut c, "e");
    texto(&mut c, "__indirect_function_table");
    c.extend([1, 0x70, 0, 0]);
    seccion(2, c);
    let mut c = Vec::new();
    leb(&mut c, n + 12);
    c.extend((0..12).map(|i| if i % 6 < 3 { 1 } else { 2 }));
    c.extend(std::iter::repeat_n(0, n as usize));
    seccion(3, c);
    // variable global 0: algún acceso pidió salir de la traza
    seccion(6, vec![1, w::I32, 1, w::NUM, 0, w::FIN]);
    // las funciones se colocan solas en la tabla del motor
    let mut c = vec![1, 0, w::NUM];
    leb_s(&mut c, base as i32 as i64);
    c.push(w::FIN);
    leb(&mut c, n);
    for i in 0..n {
        leb(&mut c, 24 + i);
    }
    seccion(9, c);
    let mut c = Vec::new();
    leb(&mut c, n + 12);
    for f in accesos.iter().chain(cuerpos) {
        leb(&mut c, f.len() as u32);
        c.extend(f);
    }
    seccion(10, c);
    m
}

/// Función de acceso a memoria número `n`: (sistema, dirección[, valor]) → [valor]. Si la página está en `tabla` va directo;
/// si no, le pide el acceso al motor y anota si hay que salir de la traza.
fn acceso(n: u32, tabla: u32) -> Vec<u8> {
    let (escribe, tam) = (n % 6 >= 3, n % 3);
    let ptr = if escribe { 3 } else { 2 };
    let mut f = vec![1, 1, w::I32];
    // if (dir < 0x04000000 && (ptr = tabla[dir >> 14])) { acceso directo; return }
    f.extend([w::LEER, 1, w::NUM]);
    leb_s(&mut f, 1 << 26);
    f.extend([w::MENOR_U, w::SI, w::VACIO, w::LEER, 1, w::NUM, 12, w::DER_U, w::NUM]);
    leb_s(&mut f, 0x3FFC);
    f.extend([w::Y, w::CARGA32, 0]);
    leb(&mut f, tabla);
    f.extend([w::DEJAR, ptr, w::SI, w::VACIO, w::LEER, ptr, w::LEER, 1, w::NUM]);
    leb_s(&mut f, 0x4000 - (1 << tam));
    f.extend([w::Y, w::SUMA]);
    if escribe {
        f.extend([w::LEER, 2, [w::GUARDA8, w::GUARDA16, w::GUARDA32][tam as usize], 0, 0]);
    } else {
        f.extend([[w::CARGA8, w::CARGA16, w::CARGA32][tam as usize], 0, 0]);
    }
    f.extend([w::VOLVER, w::FIN, w::FIN, w::LEER, 0, w::LEER, 1]);
    if escribe {
        f.extend([w::LEER, 2]);
    }
    f.extend([w::LLAMAR, n as u8, w::GLOBAL, 0, w::LEER, 0, w::CARGA8, 0]);
    leb(&mut f, (offset_of!(Sistema, jit) + offset_of!(Jit, salir)) as u32);
    f.extend([w::O, w::A_GLOBAL, 0, w::FIN]);
    f
}

// ---------------------------------------------------------------- traducción
/// Variables locales de cada traza. 0-2 son los parámetros; r0-r14 van en 3-17.
mod l {
    pub const SIS: u32 = 0;
    pub const CPU: u32 = 1;
    pub const QUEDAN: u32 = 2;
    pub const R0: u32 = 3;
    pub const HECHAS: u32 = 18;
    /// Banderas: N en el bit 31 de `N`; Z si `Z` es cero; C en 0/1; V en el bit 31 de `V`.
    pub const N: u32 = 19;
    pub const Z: u32 = 20;
    pub const C: u32 = 21;
    pub const V: u32 = 22;
    pub const PC: u32 = 23;
    pub const THUMB: u32 = 24;
    pub const ATRAS: u32 = 25;
    pub const ESCRIBIO: u32 = 26;
    /// Temporales: dirección, valor, puntero, segundo operando, su acarreo y dos de uso libre.
    pub const DIR: u32 = 28;
    pub const VAL: u32 = 29;
    pub const PTR: u32 = 30;
    pub const OP2: u32 = 31;
    pub const CSH: u32 = 32;
    pub const X: u32 = 33;
    pub const Y: u32 = 34;
    pub const LARGO: u32 = 35;
    pub const N32: u32 = 32; // cuántas de 32 bits hay después de los parámetros
}

/// Qué pasó con una instrucción.
enum Paso {
    Sigue,
    /// sigue en otra dirección (salto fijo)
    En(u32),
    /// todos los caminos salen de la traza
    Fin,
    /// no se sabe traducir
    No,
}

#[derive(Clone, Copy, PartialEq)]
enum Tam {
    B8,
    B16,
    B32,
}

struct Traductor {
    c: Vec<u8>,
    proc: usize,
    v5: bool,
    thumb: bool,
    inicio: u32,
    /// valor de r15 que ve la instrucción en curso
    r15: u32,
    /// instrucciones ya traducidas
    k: u32,
    usados: u32,
    cambiados: u32,
    lee_banderas: bool,
    pone_banderas: bool,
    /// niveles de bloque abiertos dentro del lazo principal
    nivel: u32,
    /// algún guardado que se ejecuta siempre (sin condición)
    guarda_siempre: bool,
    con_condicion: bool,
    /// la instrucción en curso llama al motor, que puede pedir la salida
    accede: bool,
    desvios: u32,
    /// lugares donde va el largo de la traza, y si ese regreso al inicio puede quedarse dentro
    vueltas: Vec<(usize, bool)>,
    /// r14 conocido tras la primera mitad de un BL de THUMB
    r14_fijo: Option<u32>,
    tabla_l: u32,
    tabla_e: u32,
    direcciones: Vec<u32>,
}

impl Traductor {
    fn traducir(s: &Sistema, proc: usize, clave: u32) -> Option<Traductor> {
        let thumb = clave & 1 != 0;
        let inicio = clave & !1;
        let (mapa, tabla_e) = if proc == 0 { (&s.pag9, &s.pag9e) } else { (&s.pag7l, &s.pag7e) };
        let mut t = Traductor {
            c: Vec::with_capacity(2048), proc, v5: proc == 0, thumb, inicio, r15: 0, k: 0, usados: 0, cambiados: 0, lee_banderas: false,
            pone_banderas: false, nivel: 0, guarda_siempre: false, con_condicion: false, accede: false, desvios: 0, vueltas: Vec::new(), r14_fijo: None,
            tabla_l: mapa.as_ptr() as usize as u32, tabla_e: tabla_e.as_ptr() as usize as u32, direcciones: Vec::new(),
        };
        let (paso, adelanto) = if thumb { (2, 4) } else { (4, 8) };
        let mut pc = inicio;
        let mut abierta = true;
        loop {
            let m = if pc >> 26 == 0 { mapa[(pc >> 14) as usize] } else { 0 };
            let repetida = t.direcciones.contains(&pc);
            t.r15 = pc.wrapping_add(adelanto);
            if m == 0 || repetida || t.k == LARGO || t.desvios >= DESVIOS {
                break;
            }
            let p = m + (pc & 0x3FFF) as usize;
            let op = unsafe { if thumb { std::ptr::read_unaligned(p as *const u16) as u32 } else { std::ptr::read_unaligned(p as *const u32) } };
            let (largo, vueltas, previo) = (t.c.len(), t.vueltas.len(), t.r14_fijo.take());
            let r = if thumb { t.thumb(op, previo) } else { t.arm(op) };
            if let Paso::No = r {
                t.c.truncate(largo);
                t.vueltas.truncate(vueltas);
                break;
            }
            t.direcciones.push(pc);
            t.k += 1;
            match r {
                Paso::Sigue => {
                    pc = pc.wrapping_add(paso);
                    // la instrucción tocó algo que obliga a volver al motor
                    if std::mem::take(&mut t.accede) {
                        t.c.extend([w::GLOBAL, 0]);
                        t.si();
                        t.salida(0, pc.wrapping_add(adelanto));
                        t.fin();
                    }
                }
                Paso::En(d) => pc = d,
                Paso::Fin => {
                    abierta = false;
                    break;
                }
                Paso::No => unreachable!(),
            }
        }
        if t.k == 0 {
            return None;
        }
        if abierta {
            t.salida(0, pc.wrapping_add(adelanto));
        }
        // ahora que se sabe el largo se completan los regresos al inicio
        for (en, dentro) in std::mem::take(&mut t.vueltas) {
            let n = if dentro { t.k } else { 0x3FFF_FFFF };
            for i in 0..5 {
                t.c[en + i] = (n >> (7 * i)) as u8 & 0x7F | if i < 4 { 0x80 } else { 0 };
            }
        }
        Some(t)
    }

    /// Función completa: variables, entrada, cuerpo y salida.
    fn cuerpo(&self) -> Vec<u8> {
        let mut e = Traductor { c: Vec::with_capacity(self.c.len() + 400), direcciones: Vec::new(), vueltas: Vec::new(), ..*self };
        e.c.extend([2, l::N32 as u8, w::I32, 1, w::I64]);
        let banderas = self.lee_banderas || self.pone_banderas;
        for r in 0..15 {
            if (self.usados | self.cambiados) >> r & 1 != 0 {
                e.leer(l::CPU);
                e.mem(w::CARGA32, offset_of!(Cpu, r) as u32 + r * 4);
                e.poner(l::R0 + r);
            }
        }
        if banderas {
            e.leer(l::CPU);
            e.mem(w::CARGA32, offset_of!(Cpu, cpsr) as u32);
            e.dejar(l::N);
            e.num(3);
            e.op(w::IZQ);
            e.poner(l::V);
            e.leer(l::N);
            e.num(29);
            e.op(w::DER_U);
            e.num(1);
            e.op(w::Y);
            e.poner(l::C);
            e.leer(l::N);
            e.num(1 << 30);
            e.op(w::Y);
            e.num(1 << 30);
            e.op(w::OX);
            e.poner(l::Z);
        }
        e.num(if self.thumb { 0x20 } else { 0 });
        e.poner(l::THUMB);
        e.c.extend([w::NUM, 0, w::A_GLOBAL, 0]);
        e.c.extend([w::BLOQUE, w::VACIO, w::LAZO, w::VACIO]);
        e.c.extend(&self.c);
        e.c.extend([w::FIN, w::FIN]);
        // salida: todo vuelve a la memoria del procesador
        for r in 0..15 {
            if self.cambiados >> r & 1 != 0 {
                e.leer(l::CPU);
                e.leer(l::R0 + r);
                e.mem(w::GUARDA32, offset_of!(Cpu, r) as u32 + r * 4);
            }
        }
        e.leer(l::CPU);
        e.leer(l::PC);
        e.mem(w::GUARDA32, offset_of!(Cpu, r) as u32 + 60);
        e.leer(l::CPU);
        e.leer(l::ATRAS);
        e.mem(w::GUARDA8, offset_of!(Cpu, atras) as u32);
        e.leer(l::CPU);
        e.leer(l::CPU);
        e.mem(w::CARGA32, offset_of!(Cpu, cpsr) as u32);
        e.num(if self.pone_banderas { 0x0FFF_FFDF } else { 0xFFFF_FFDF });
        e.op(w::Y);
        e.leer(l::THUMB);
        e.op(w::O);
        if self.pone_banderas {
            e.leer(l::N);
            e.num(1 << 31);
            e.op(w::Y);
            e.op(w::O);
            e.leer(l::Z);
            e.op(w::CERO);
            e.num(30);
            e.op(w::IZQ);
            e.op(w::O);
            e.leer(l::C);
            e.num(29);
            e.op(w::IZQ);
            e.op(w::O);
            e.leer(l::V);
            e.num(31);
            e.op(w::DER_U);
            e.num(28);
            e.op(w::IZQ);
            e.op(w::O);
        }
        e.mem(w::GUARDA32, offset_of!(Cpu, cpsr) as u32);
        // las escrituras se cuentan: así se distingue un bucle de espera de uno que trabaja
        e.leer(l::SIS);
        e.leer(l::SIS);
        e.mem(w::CARGA64, offset_of!(Sistema, escr) as u32);
        e.leer(l::ESCRIBIO);
        e.op(w::A64_U);
        e.op(w::SUMA64);
        e.mem(w::GUARDA64, offset_of!(Sistema, escr) as u32);
        e.leer(l::HECHAS);
        e.op(w::FIN);
        e.c
    }

    // -------------------------------------------------------- piezas básicas
    fn op(&mut self, o: u8) {
        self.c.push(o);
    }
    fn num(&mut self, v: u32) {
        self.c.push(w::NUM);
        leb_s(&mut self.c, v as i32 as i64);
    }
    fn leer(&mut self, v: u32) {
        self.c.push(w::LEER);
        leb(&mut self.c, v);
    }
    fn poner(&mut self, v: u32) {
        self.c.push(w::PONER);
        leb(&mut self.c, v);
    }
    fn dejar(&mut self, v: u32) {
        self.c.push(w::DEJAR);
        leb(&mut self.c, v);
    }
    fn mem(&mut self, o: u8, desde: u32) {
        self.c.extend([o, 0]);
        leb(&mut self.c, desde);
    }
    /// `a op número`, con `a` en la pila
    fn con(&mut self, o: u8, v: u32) {
        self.num(v);
        self.op(o);
    }
    fn si(&mut self) {
        self.c.extend([w::SI, w::VACIO]);
        self.nivel += 1;
    }
    fn sino(&mut self) {
        self.op(w::SINO);
    }
    fn bloque(&mut self) {
        self.c.extend([w::BLOQUE, w::VACIO]);
        self.nivel += 1;
    }
    fn fin(&mut self) {
        self.op(w::FIN);
        self.nivel -= 1;
    }
    fn reg(&mut self, r: u32) {
        if r == 15 {
            self.num(self.r15);
        } else {
            self.usados |= 1 << r;
            self.leer(l::R0 + r);
        }
    }
    fn a_reg(&mut self, r: u32) {
        debug_assert!(r < 15);
        self.cambiados |= 1 << r;
        self.poner(l::R0 + r);
    }
    // -------------------------------------------------------- salidas
    /// Sale con r15 fijo; `mas` suma la instrucción en curso si todavía no está contada.
    fn salida(&mut self, mas: u32, r15: u32) {
        self.num(r15);
        self.poner(l::PC);
        self.salir_contando(mas);
    }
    fn salir_contando(&mut self, mas: u32) {
        self.leer(l::HECHAS);
        self.con(w::SUMA, self.k + mas);
        self.poner(l::HECHAS);
        self.ir(1);
    }
    /// Salta al lazo principal (0) o a la salida de la traza (1), desde cualquier nivel.
    fn ir(&mut self, donde: u32) {
        self.op(w::IR);
        let n = self.nivel + donde;
        leb(&mut self.c, n);
    }

    /// Salto a una dirección conocida, sin cambiar entre ARM y THUMB. `sigue` = la traza puede continuar allí.
    fn saltar_fijo(&mut self, destino: u32, sigue: bool) -> Paso {
        let actual = self.r15.wrapping_sub(if self.thumb { 4 } else { 8 });
        let d = destino & !1;
        let atras = d < actual && actual - d <= 0x40;
        let destino = if self.thumb { d } else { destino & !3 };
        if destino == self.inicio {
            // de vuelta al principio: otra pasada sin salir, si queda turno para una traza entera. Un bucle corto que no guarda
            // nada puede ser una espera, y eso lo decide el motor
            self.leer(l::HECHAS);
            self.con(w::SUMA, self.k + 1);
            self.poner(l::HECHAS);
            self.leer(l::QUEDAN);
            self.leer(l::HECHAS);
            self.op(w::RESTA);
            self.op(w::NUM);
            self.vueltas.push((self.c.len(), !atras || self.guarda_siempre));
            self.c.extend([0; 5]);
            self.op(w::MAYORIG_S);
            self.si();
            self.ir(0);
            self.fin();
            self.leer(l::HECHAS);
            self.con(w::RESTA, self.k + 1);
            self.poner(l::HECHAS);
        } else if sigue && !atras && !self.direcciones.contains(&destino) {
            return Paso::En(destino);
        }
        if atras {
            self.num(1);
            self.poner(l::ATRAS);
        }
        self.salida(1, destino.wrapping_add(if self.thumb { 4 } else { 8 }));
        Paso::Fin
    }

    /// Salto a la dirección que está en `X`. `cambia` = el bit 0 elige entre ARM y THUMB.
    fn saltar_a_x(&mut self, cambia: bool) -> Paso {
        if cambia {
            self.leer(l::X);
            self.con(w::Y, 1);
            self.con(w::IZQ, 5);
            self.poner(l::THUMB);
        }
        // r15 = destino alineado + 4 en THUMB, + 8 en ARM
        self.leer(l::X);
        self.con(w::Y, !1);
        self.con(w::SUMA, 4);
        self.leer(l::X);
        self.con(w::Y, !3);
        self.con(w::SUMA, 8);
        self.leer(l::THUMB);
        self.op(w::ELEGIR);
        self.poner(l::PC);
        // hacia atrás y cerca: 1 <= actual - destino <= 0x40
        self.num(self.r15.wrapping_sub(9));
        self.leer(l::THUMB);
        self.con(w::DER_U, 3);
        self.op(w::SUMA);
        self.leer(l::X);
        self.con(w::Y, !1);
        self.op(w::RESTA);
        self.con(w::MENOR_U, 0x40);
        self.poner(l::ATRAS);
        self.salir_contando(1);
        Paso::Fin
    }

    // -------------------------------------------------------- banderas
    /// Deja en la pila si se cumple la condición (0 a 13).
    fn condicion(&mut self, c: u32) {
        self.lee_banderas = true;
        match c >> 1 {
            0 => {
                self.leer(l::Z);
                self.op(w::CERO);
            }
            1 => self.leer(l::C),
            2 => {
                self.leer(l::N);
                self.con(w::DER_U, 31);
            }
            3 => {
                self.leer(l::V);
                self.con(w::DER_U, 31);
            }
            4 => {
                // C y no Z
                self.leer(l::C);
                self.leer(l::Z);
                self.con(w::DISTINTO, 0);
                self.op(w::Y);
            }
            5 | 6 => {
                // N == V, y para la 12 además no Z
                self.leer(l::N);
                self.leer(l::V);
                self.op(w::OX);
                self.con(w::MAYORIG_S, 0);
                if c >> 1 == 6 {
                    self.leer(l::Z);
                    self.con(w::DISTINTO, 0);
                    self.op(w::Y);
                }
            }
            _ => unreachable!(),
        }
        if c & 1 != 0 {
            self.op(w::CERO);
        }
    }
    /// N y Z según la variable `v`.
    fn nz(&mut self, v: u32) {
        self.pone_banderas = true;
        self.leer(v);
        self.dejar(l::N);
        self.poner(l::Z);
    }

    // -------------------------------------------------------- operaciones
    /// Desplazamiento por una cantidad fija: `v` en la pila → resultado en `OP2` y, si se pide, el acarreo en `CSH`.
    /// Devuelve si el acarreo cambia.
    fn desplazar_fijo(&mut self, tipo: u32, n: u32, acarreo: bool) -> bool {
        self.poner(l::OP2);
        if tipo == 0 && n == 0 {
            return false;
        }
        if acarreo {
            // el último bit que sale
            self.leer(l::OP2);
            let bit = match tipo {
                0 => 32 - n,
                3 if n == 0 => 0,
                _ => (n + 31) & 31,
            };
            self.con(w::DER_U, bit);
            self.con(w::Y, 1);
            self.poner(l::CSH);
        }
        match (tipo, n) {
            (1, 0) => self.num(0),
            (3, 0) => {
                // rotación a través del acarreo
                self.lee_banderas = true;
                self.leer(l::C);
                self.con(w::IZQ, 31);
                self.leer(l::OP2);
                self.con(w::DER_U, 1);
                self.op(w::O);
            }
            _ => {
                self.leer(l::OP2);
                self.con([w::IZQ, w::DER_U, w::DER_S, w::ROTAR][tipo as usize], if n == 0 { 31 } else { n });
            }
        }
        self.poner(l::OP2);
        true
    }

    /// Desplazamiento por registro: valor en `OP2` y cantidad (0-255) en `Y` → resultado en `OP2` y acarreo en `CSH`.
    fn desplazar_variable(&mut self, tipo: u32, acarreo: bool) {
        if acarreo {
            self.lee_banderas = true;
            // cantidad 0: el acarreo no cambia; si no, el último bit que sale (0 si se pasó de 32, salvo en ASR y ROR)
            self.leer(l::C);
            self.leer(l::OP2);
            match tipo {
                0 => {
                    self.num(32);
                    self.leer(l::Y);
                    self.op(w::RESTA);
                    self.op(w::DER_U);
                }
                2 => {
                    // min(cantidad - 1, 31)
                    self.leer(l::Y);
                    self.con(w::RESTA, 1);
                    self.num(31);
                    self.leer(l::Y);
                    self.con(w::MENOR_U, 32);
                    self.op(w::ELEGIR);
                    self.op(w::DER_U);
                }
                _ => {
                    self.leer(l::Y);
                    self.con(w::RESTA, 1);
                    self.op(w::DER_U);
                }
            }
            self.con(w::Y, 1);
            if tipo < 2 {
                self.leer(l::Y);
                self.con(w::MENOR_U, 33);
                self.op(w::Y);
            }
            self.leer(l::Y);
            self.op(w::CERO);
            self.op(w::ELEGIR);
            self.poner(l::CSH);
        }
        self.leer(l::OP2);
        match tipo {
            0 | 1 => {
                self.leer(l::Y);
                self.op(if tipo == 0 { w::IZQ } else { w::DER_U });
                self.num(0);
                self.leer(l::Y);
                self.con(w::MENOR_U, 32);
                self.op(w::ELEGIR);
            }
            2 => {
                self.leer(l::Y);
                self.num(31);
                self.leer(l::Y);
                self.con(w::MENOR_U, 32);
                self.op(w::ELEGIR);
                self.op(w::DER_S);
            }
            _ => {
                self.leer(l::Y);
                self.op(w::ROTAR);
            }
        }
        self.poner(l::OP2);
    }

    /// Operación aritmética o lógica (numeración de ARM) entre `DIR` y `OP2` → `X`. Con `s` actualiza las banderas;
    /// `acarreo` = las lógicas toman C de `CSH`.
    fn alu(&mut self, codigo: u32, s: bool, acarreo: bool) {
        let (mut a, mut b) = (l::DIR, l::OP2);
        if matches!(codigo, 3 | 7) {
            (a, b) = (b, a);
        }
        match codigo {
            0 | 8 | 1 | 9 | 12 => {
                self.leer(a);
                self.leer(b);
                self.op(match codigo { 0 | 8 => w::Y, 12 => w::O, _ => w::OX });
            }
            13 => self.leer(b),
            14 => {
                self.leer(a);
                self.leer(b);
                self.con(w::OX, !0);
                self.op(w::Y);
            }
            15 => {
                self.leer(b);
                self.con(w::OX, !0);
            }
            2 | 3 | 10 => {
                self.leer(a);
                self.leer(b);
                self.op(w::RESTA);
            }
            4 | 11 => {
                self.leer(a);
                self.leer(b);
                self.op(w::SUMA);
            }
            _ => {
                // con acarreo: a + b + C, o a + !b + C
                self.lee_banderas = true;
                if codigo != 5 {
                    self.leer(b);
                    self.con(w::OX, !0);
                    self.poner(b);
                }
                self.leer(a);
                self.leer(b);
                self.op(w::SUMA);
                self.leer(l::C);
                self.op(w::SUMA);
            }
        }
        self.poner(l::X);
        if !s {
            return;
        }
        match codigo {
            2 | 3 | 10 => {
                self.leer(a);
                self.leer(b);
                self.op(w::MAYORIG_U);
                self.poner(l::C);
                self.desborde(a, b, false);
            }
            4 | 11 => {
                self.leer(l::X);
                self.leer(a);
                self.op(w::MENOR_U);
                self.poner(l::C);
                self.desborde(a, b, true);
            }
            5..=7 => {
                // acarreo de a + b + C: ((a & b) | ((a | b) & !r)) >> 31
                self.leer(a);
                self.leer(b);
                self.op(w::Y);
                self.leer(a);
                self.leer(b);
                self.op(w::O);
                self.leer(l::X);
                self.con(w::OX, !0);
                self.op(w::Y);
                self.op(w::O);
                self.con(w::DER_U, 31);
                self.poner(l::C);
                self.desborde(a, b, true); // `b` ya está negado en las restas
            }
            _ if acarreo => {
                self.leer(l::CSH);
                self.poner(l::C);
            }
            _ => {}
        }
        self.nz(l::X);
    }
    /// V de una suma (`a` y `b` del mismo signo y el resultado de otro) o de una resta.
    fn desborde(&mut self, a: u32, b: u32, suma: bool) {
        self.leer(a);
        self.leer(b);
        self.op(w::OX);
        if suma {
            self.con(w::OX, !0);
        }
        self.leer(a);
        self.leer(l::X);
        self.op(w::OX);
        self.op(w::Y);
        self.poner(l::V);
    }

    // -------------------------------------------------------- memoria
    /// Llama a la función de acceso `n` (0-2 leer 8, 16, 32 bits; 3-5 escribir) del procesador de la traza.
    fn acceder(&mut self, n: u32) {
        self.accede = true;
        self.op(w::LLAMAR);
        let f = 12 + n + self.proc as u32 * 6;
        leb(&mut self.c, f);
    }
    /// `VAL` = memoria[`DIR`]
    fn cargar(&mut self, tam: Tam, signo: bool) {
        self.leer(l::SIS);
        self.leer(l::DIR);
        self.acceder(tam as u32);
        match (tam, signo) {
            (Tam::B8, true) => self.op(w::EXT8),
            (Tam::B16, true) => self.op(w::EXT16),
            _ => {}
        }
        self.poner(l::VAL);
    }
    /// memoria[`DIR`] = `VAL`
    fn guardar(&mut self, tam: Tam) {
        self.marcar_guardado();
        self.leer(l::SIS);
        self.leer(l::DIR);
        self.leer(l::VAL);
        self.acceder(3 + tam as u32);
    }
    fn marcar_guardado(&mut self) {
        self.num(1);
        self.poner(l::ESCRIBIO);
        self.guarda_siempre |= !self.con_condicion;
    }

    /// Varios registros desde o hacia `DIR` en adelante. Si no cruza de página van directo; si no, uno por uno.
    /// El valor de r15, si se carga, queda en `X`. `base` = (registro, variable con el valor que se guarda en su lugar).
    fn varios(&mut self, lista: u32, carga: bool, base: Option<(u32, u32)>) {
        if !carga {
            self.marcar_guardado();
        }
        let n = lista.count_ones();
        let regs: Vec<u32> = (0..16).filter(|r| lista >> r & 1 != 0).collect();
        let directo = n > 2;
        if directo {
            // todo en la misma página: se busca una sola vez
            self.bloque();
            self.bloque();
            self.leer(l::DIR);
            self.leer(l::DIR);
            self.con(w::SUMA, 4 * n - 4);
            self.op(w::OX);
            self.con(w::DER_U, 14);
            self.leer(l::DIR);
            self.con(w::MAYORIG_U, 1 << 26);
            self.op(w::O);
            self.c.extend([w::IR_SI, 0]);
            self.leer(l::DIR);
            self.con(w::DER_U, 12);
            self.con(w::Y, 0x3FFC);
            self.mem(w::CARGA32, if carga { self.tabla_l } else { self.tabla_e });
            self.dejar(l::PTR);
            self.op(w::CERO);
            self.c.extend([w::IR_SI, 0]);
            self.leer(l::PTR);
            self.leer(l::DIR);
            self.con(w::Y, 0x3FFC);
            self.op(w::SUMA);
            self.poner(l::PTR);
            for (i, &r) in regs.iter().enumerate() {
                self.leer(l::PTR);
                if carga {
                    self.mem(w::CARGA32, 4 * i as u32);
                    self.a_reg_o_x(r);
                } else {
                    self.valor_guardado(r, base);
                    self.mem(w::GUARDA32, 4 * i as u32);
                }
            }
            self.c.extend([w::IR, 1]);
            self.fin();
        }
        for (i, &r) in regs.iter().enumerate() {
            self.leer(l::SIS);
            self.leer(l::DIR);
            if i > 0 {
                self.con(w::SUMA, 4 * i as u32);
            }
            if carga {
                self.acceder(2);
                self.a_reg_o_x(r);
            } else {
                self.valor_guardado(r, base);
                self.acceder(5);
            }
        }
        if directo {
            self.fin();
        }
    }
    fn a_reg_o_x(&mut self, r: u32) {
        if r == 15 { self.poner(l::X) } else { self.a_reg(r) }
    }
    fn valor_guardado(&mut self, r: u32, base: Option<(u32, u32)>) {
        match base {
            Some((b, v)) if b == r => self.leer(v),
            _ if r == 15 => self.num(self.r15.wrapping_add(4)),
            _ => self.reg(r),
        }
    }

    // -------------------------------------------------------- ARM
    fn arm(&mut self, op: u32) -> Paso {
        let cond = op >> 28;
        if cond == 14 {
            return self.arm_accion(op, true);
        }
        if cond == 15 {
            if self.v5 && (op >> 25) & 7 == 5 {
                // BLX con desplazamiento: pasa a THUMB
                let d = self.r15.wrapping_add(((((op & 0x00FF_FFFF) << 8) as i32) >> 6) as u32).wrapping_add((op >> 24 & 1) * 2);
                self.num(self.r15.wrapping_sub(4));
                self.a_reg(14);
                self.num(d | 1);
                self.poner(l::X);
                return self.saltar_a_x(true);
            }
            return Paso::Sigue; // PLD y demás: no hacen nada
        }
        self.condicion(cond);
        self.si();
        self.desvios += (op >> 25 & 7 == 5) as u32;
        self.con_condicion = true;
        let r = self.arm_accion(op, false);
        self.con_condicion = false;
        self.fin();
        match r {
            Paso::No => Paso::No,
            _ => Paso::Sigue,
        }
    }

    /// La instrucción sin mirar su condición. `sigue` = un salto fijo puede continuar la traza.
    fn arm_accion(&mut self, op: u32, sigue: bool) -> Paso {
        let rn = op >> 16 & 15;
        let rd = op >> 12 & 15;
        let rm = op & 15;
        match op >> 25 & 7 {
            0 if op & 0x90 == 0x90 => match op & 0x60 {
                0 if op & 0x0FC0_00F0 == 0x90 => self.multiplicar(op),
                0 if op & 0x0F80_00F0 == 0x0080_0090 => self.multiplicar_largo(op),
                0 => Paso::No,
                _ => self.media_palabra(op),
            },
            0 if op & 0x0190_0000 == 0x0100_0000 => {
                if op & 0x0FFF_FFD0 == 0x012F_FF10 && (self.v5 || op & 0x20 == 0) {
                    // BX y BLX con registro
                    self.reg(rm);
                    self.poner(l::X);
                    if op & 0x20 != 0 {
                        self.num(self.r15.wrapping_sub(4));
                        self.a_reg(14);
                    }
                    return self.saltar_a_x(true);
                }
                if !self.v5 || rd == 15 || rm == 15 {
                    return Paso::No;
                }
                if op & 0x0FFF_0FF0 == 0x016F_0F10 {
                    self.reg(rm);
                    self.op(w::CEROS);
                    self.a_reg(rd);
                    return Paso::Sigue;
                }
                if op & 0x0F90_0090 == 0x0100_0080 && rn != 15 { self.multiplicar_mitades(op) } else { Paso::No }
            }
            0 | 1 => self.datos(op),
            2 | 3 => {
                let registro = op & 0x0200_0000 != 0;
                if registro && op & 0x10 != 0 {
                    return Paso::Sigue; // no definida
                }
                let (pre, sube, byte, escribe, carga) = (op >> 24 & 1 != 0, op >> 23 & 1 != 0, op >> 22 & 1 != 0, op >> 21 & 1 != 0, op >> 20 & 1 != 0);
                if registro {
                    self.reg(rm);
                    self.desplazar_fijo(op >> 5 & 3, op >> 7 & 31, false);
                } else {
                    self.num(op & 0xFFF);
                    self.poner(l::OP2);
                }
                if !self.direccion(rn, pre, sube, escribe) {
                    return Paso::No;
                }
                let tam = if byte { Tam::B8 } else { Tam::B32 };
                if !carga {
                    self.valor_guardado(rd, None);
                    self.poner(l::VAL);
                    self.guardar(tam);
                    self.escribir_base(rn, pre, escribe);
                    return Paso::Sigue;
                }
                self.cargar(tam, false);
                if rn != rd {
                    self.escribir_base(rn, pre, escribe);
                }
                self.leer(l::VAL);
                if !byte {
                    self.leer(l::DIR);
                    self.con(w::IZQ, 3);
                    self.op(w::ROTAR);
                }
                if rd == 15 {
                    self.poner(l::X);
                    return self.saltar_a_x(self.v5);
                }
                self.a_reg(rd);
                Paso::Sigue
            }
            4 => self.bloque_arm(op),
            5 => {
                let destino = self.r15.wrapping_add((((op & 0x00FF_FFFF) << 8) as i32 >> 6) as u32);
                if op & 0x0100_0000 != 0 {
                    self.num(self.r15.wrapping_sub(4));
                    self.a_reg(14);
                }
                self.saltar_fijo(destino, sigue)
            }
            _ => Paso::No,
        }
    }

    /// `Y` = base ± `OP2`; `DIR` = dirección del acceso. Falso si no se puede (base r15 con escritura).
    fn direccion(&mut self, rn: u32, pre: bool, sube: bool, escribe: bool) -> bool {
        if rn == 15 && (!pre || escribe) {
            return false;
        }
        self.reg(rn);
        self.dejar(l::DIR);
        self.leer(l::OP2);
        self.op(if sube { w::SUMA } else { w::RESTA });
        if pre {
            self.dejar(l::DIR);
        }
        self.poner(l::Y);
        true
    }
    fn escribir_base(&mut self, rn: u32, pre: bool, escribe: bool) {
        if !pre || escribe {
            self.leer(l::Y);
            self.a_reg(rn);
        }
    }

    fn datos(&mut self, op: u32) -> Paso {
        let (codigo, s) = (op >> 21 & 15, op >> 20 & 1 != 0);
        let (rn, rd, rm) = (op >> 16 & 15, op >> 12 & 15, op & 15);
        let compara = (8..=11).contains(&codigo);
        if (compara && !s) || (s && rd == 15) {
            return Paso::No; // estado del procesador, o vuelta de una excepción
        }
        let logica = matches!(codigo, 0 | 1 | 8 | 9 | 12..=15);
        let mut acarreo = false;
        let mut extra = 0;
        if op & 0x0200_0000 != 0 {
            let rot = (op >> 8 & 15) * 2;
            let v = (op & 0xFF).rotate_right(rot);
            self.num(v);
            self.poner(l::OP2);
            if s && logica && rot != 0 {
                self.num(v >> 31);
                self.poner(l::CSH);
                acarreo = true;
            }
        } else if op & 0x10 != 0 {
            extra = 4; // con desplazamiento por registro, r15 se ve 4 más adelante
            self.reg(op >> 8 & 15);
            self.con(w::Y, 0xFF);
            self.poner(l::Y);
            if rm == 15 { self.num(self.r15 + 4) } else { self.reg(rm) }
            self.poner(l::OP2);
            acarreo = s && logica;
            self.desplazar_variable(op >> 5 & 3, acarreo);
        } else {
            self.reg(rm);
            acarreo = self.desplazar_fijo(op >> 5 & 3, op >> 7 & 31, s && logica) && s && logica;
        }
        if !matches!(codigo, 13 | 15) {
            if rn == 15 { self.num(self.r15 + extra) } else { self.reg(rn) }
            self.poner(l::DIR);
        }
        self.alu(codigo, s, acarreo);
        if compara {
            return Paso::Sigue;
        }
        if rd == 15 {
            return self.saltar_a_x(false);
        }
        self.leer(l::X);
        self.a_reg(rd);
        Paso::Sigue
    }

    fn multiplicar(&mut self, op: u32) -> Paso {
        let (rd, rn, rs, rm) = (op >> 16 & 15, op >> 12 & 15, op >> 8 & 15, op & 15);
        if rd == 15 {
            return Paso::No;
        }
        self.reg(rm);
        self.reg(rs);
        self.op(w::POR);
        if op & 0x0020_0000 != 0 {
            self.reg(rn);
            self.op(w::SUMA);
        }
        self.dejar(l::X);
        self.a_reg(rd);
        if op & 0x0010_0000 != 0 {
            self.nz(l::X);
        }
        Paso::Sigue
    }

    fn multiplicar_largo(&mut self, op: u32) -> Paso {
        let (alto, bajo, rs, rm) = (op >> 16 & 15, op >> 12 & 15, op >> 8 & 15, op & 15);
        if alto == 15 || bajo == 15 {
            return Paso::No;
        }
        let a64 = if op & 0x0040_0000 != 0 { w::A64_S } else { w::A64_U };
        self.reg(rm);
        self.op(a64);
        self.reg(rs);
        self.op(a64);
        self.op(w::POR64);
        self.poner(l::LARGO);
        self.fin_largo(alto, bajo, op & 0x0020_0000 != 0);
        if op & 0x0010_0000 != 0 {
            self.pone_banderas = true;
            self.reg(alto);
            self.dejar(l::N);
            self.reg(bajo);
            self.op(w::O);
            self.poner(l::Z);
            if alto == bajo {
                // el resultado bajo se perdió: las banderas salen del producto completo
                return Paso::No;
            }
        }
        Paso::Sigue
    }
    /// Guarda `LARGO` en el par de registros, sumándole antes lo que tenían si `acumula`.
    fn fin_largo(&mut self, alto: u32, bajo: u32, acumula: bool) {
        self.leer(l::LARGO);
        if acumula {
            self.reg(alto);
            self.op(w::A64_U);
            self.c.extend([w::NUM64, 32, w::IZQ64]);
            self.reg(bajo);
            self.op(w::A64_U);
            self.op(w::O64);
            self.op(w::SUMA64);
        }
        self.dejar(l::LARGO);
        self.op(w::A32);
        self.a_reg(bajo);
        self.leer(l::LARGO);
        self.c.extend([w::NUM64, 32, w::DER_U64]);
        self.op(w::A32);
        self.a_reg(alto);
    }

    /// Multiplicaciones de 16 bits de ARMv5: SMULxy, SMLAxy, SMULWy, SMLAWy y SMLALxy.
    fn multiplicar_mitades(&mut self, op: u32) -> Paso {
        let (rd, rn, rs, rm) = (op >> 16 & 15, op >> 12 & 15, op >> 8 & 15, op & 15);
        let (x, y) = (op & 0x20 != 0, op & 0x40 != 0);
        let mitad = |t: &mut Traductor, r: u32, alta: bool| {
            t.reg(r);
            if alta { t.con(w::DER_S, 16) } else { t.op(w::EXT16) }
        };
        if rs == 15 {
            return Paso::No;
        }
        let tipo = op >> 21 & 3;
        if tipo == 1 {
            self.reg(rm);
            self.op(w::A64_S);
            mitad(self, rs, y);
            self.op(w::A64_S);
            self.op(w::POR64);
            self.c.extend([w::NUM64, 16, w::DER_S64]);
            self.op(w::A32);
        } else {
            mitad(self, rm, x);
            mitad(self, rs, y);
            self.op(w::POR);
        }
        if tipo == 2 {
            self.op(w::A64_S);
            self.poner(l::LARGO);
            self.fin_largo(rd, rn, true);
            return Paso::Sigue;
        }
        let acumula = tipo == 0 || (tipo == 1 && !x);
        if !acumula {
            self.a_reg(rd);
            return Paso::Sigue;
        }
        // con acumulación: si se desborda queda marcado en la bandera Q
        self.poner(l::DIR);
        self.reg(rn);
        self.poner(l::OP2);
        self.leer(l::DIR);
        self.leer(l::OP2);
        self.op(w::SUMA);
        self.poner(l::X);
        self.leer(l::DIR);
        self.leer(l::X);
        self.op(w::OX);
        self.leer(l::OP2);
        self.leer(l::X);
        self.op(w::OX);
        self.op(w::Y);
        self.con(w::MENOR_S, 0);
        self.si();
        self.leer(l::CPU);
        self.leer(l::CPU);
        self.mem(w::CARGA32, offset_of!(Cpu, cpsr) as u32);
        self.con(w::O, 1 << 27);
        self.mem(w::GUARDA32, offset_of!(Cpu, cpsr) as u32);
        self.fin();
        self.leer(l::X);
        self.a_reg(rd);
        Paso::Sigue
    }

    fn media_palabra(&mut self, op: u32) -> Paso {
        let (pre, sube, inmediato, escribe, carga) = (op >> 24 & 1 != 0, op >> 23 & 1 != 0, op >> 22 & 1 != 0, op >> 21 & 1 != 0, op >> 20 & 1 != 0);
        let (rn, rd, sh) = (op >> 16 & 15, op >> 12 & 15, op >> 5 & 3);
        if !carga && sh >= 2 && (!self.v5 || rd >= 14) {
            return Paso::Sigue; // no definida
        }
        if carga && rd == 15 {
            return Paso::No;
        }
        if inmediato { self.num(op >> 4 & 0xF0 | op & 15) } else { self.reg(op & 15) }
        self.poner(l::OP2);
        if !self.direccion(rn, pre, sube, escribe) {
            return Paso::No;
        }
        if !carga && sh >= 2 {
            // LDRD y STRD: dos palabras con el par Rd, Rd+1
            self.varios(3 << rd, sh == 2, None);
            self.escribir_base(rn, pre, escribe);
            return Paso::Sigue;
        }
        if !carga {
            self.valor_guardado(rd, None);
            self.poner(l::VAL);
            self.guardar(Tam::B16);
            self.escribir_base(rn, pre, escribe);
            return Paso::Sigue;
        }
        self.cargar_media(sh);
        if rn != rd {
            self.escribir_base(rn, pre, escribe);
        }
        self.leer(l::VAL);
        self.a_reg(rd);
        Paso::Sigue
    }
    /// `VAL` = media palabra (1), byte con signo (2) o media palabra con signo (3), con las rarezas de las direcciones impares.
    fn cargar_media(&mut self, sh: u32) {
        match sh {
            1 => {
                self.cargar(Tam::B16, false);
                self.leer(l::VAL);
                self.leer(l::DIR);
                self.con(w::Y, 1);
                self.con(w::IZQ, 3);
                self.op(w::ROTAR);
                self.poner(l::VAL);
            }
            2 => self.cargar(Tam::B8, true),
            _ => {
                self.leer(l::DIR);
                self.con(w::Y, 1);
                self.si();
                self.cargar(Tam::B8, true);
                self.sino();
                self.cargar(Tam::B16, true);
                self.fin();
            }
        }
    }

    fn bloque_arm(&mut self, op: u32) -> Paso {
        let (pre, sube, con_s, escribe, carga) = (op >> 24 & 1 != 0, op >> 23 & 1 != 0, op >> 22 & 1 != 0, op >> 21 & 1 != 0, op >> 20 & 1 != 0);
        let (rn, lista) = (op >> 16 & 15, op & 0xFFFF);
        if con_s || lista == 0 || rn == 15 {
            return Paso::No;
        }
        let bytes = 4 * lista.count_ones();
        let desde = match (sube, pre) {
            (true, false) => 0,
            (true, true) => 4,
            (false, false) => 4u32.wrapping_sub(bytes),
            (false, true) => 0u32.wrapping_sub(bytes),
        };
        self.varios_con_base(rn, lista, carga, escribe, desde, if sube { bytes } else { 0u32.wrapping_sub(bytes) });
        if carga && lista & 0x8000 != 0 {
            return self.saltar_a_x(self.v5);
        }
        Paso::Sigue
    }
    /// Transferencia múltiple con registro base: empieza en base + `desde` y la base queda en base + `avance`.
    fn varios_con_base(&mut self, rn: u32, lista: u32, carga: bool, escribe: bool, desde: u32, avance: u32) {
        self.reg(rn);
        self.dejar(l::DIR);
        self.con(w::SUMA, avance);
        self.poner(l::Y);
        self.leer(l::DIR);
        self.con(w::SUMA, desde);
        self.poner(l::DIR);
        let en_lista = lista >> rn & 1 != 0;
        // si la base se guarda y no es la primera, se guarda ya actualizada
        let base = if !carga && escribe && en_lista && lista.trailing_zeros() != rn { Some((rn, l::Y)) } else { None };
        self.varios(lista, carga, base);
        if escribe && !(carga && en_lista) {
            self.leer(l::Y);
            self.a_reg(rn);
        }
    }

    // -------------------------------------------------------- THUMB
    /// Suma, resta o comparación con operandos en `DIR` y `OP2`; el resultado va a `rd` si se indica.
    fn alu_a(&mut self, codigo: u32, rd: Option<u32>) -> Paso {
        self.alu(codigo, true, false);
        if let Some(rd) = rd {
            self.leer(l::X);
            self.a_reg(rd);
        }
        Paso::Sigue
    }

    fn thumb(&mut self, op: u32, r14: Option<u32>) -> Paso {
        let (rd, rs, r6) = (op & 7, op >> 3 & 7, op >> 6 & 7);
        let r8 = op >> 8 & 7;
        let imm5 = op >> 6 & 31;
        match op >> 12 {
            0 | 1 if op >> 11 & 3 == 3 => {
                self.reg(rs);
                self.poner(l::DIR);
                if op & 0x400 != 0 { self.num(r6) } else { self.reg(r6) }
                self.poner(l::OP2);
                self.alu_a(if op & 0x200 != 0 { 2 } else { 4 }, Some(rd))
            }
            0 | 1 => {
                self.reg(rs);
                let c = self.desplazar_fijo(op >> 11 & 3, imm5, true);
                self.alu(13, true, c);
                self.leer(l::X);
                self.a_reg(rd);
                Paso::Sigue
            }
            2 | 3 => {
                let codigo = [13, 10, 4, 2][(op >> 11 & 3) as usize];
                if codigo != 13 {
                    self.reg(r8);
                    self.poner(l::DIR);
                }
                self.num(op & 0xFF);
                self.poner(l::OP2);
                self.alu_a(codigo, if codigo == 10 { None } else { Some(r8) })
            }
            4 if op & 0x0C00 == 0 => self.alu_thumb(op >> 6 & 15, rd, rs),
            4 if op & 0x0C00 == 0x0400 => self.altos_thumb(op),
            4 => {
                self.num((self.r15 & !3).wrapping_add((op & 0xFF) << 2));
                self.poner(l::DIR);
                self.cargar(Tam::B32, false);
                self.leer(l::VAL);
                self.a_reg(r8);
                Paso::Sigue
            }
            5 => {
                self.reg(rs);
                self.reg(r6);
                self.op(w::SUMA);
                self.poner(l::DIR);
                match op >> 9 & 7 {
                    0 => self.guardar_reg(rd, Tam::B32),
                    1 => self.guardar_reg(rd, Tam::B16),
                    2 => self.guardar_reg(rd, Tam::B8),
                    3 => {
                        self.cargar_media(2);
                        self.leer(l::VAL);
                        self.a_reg(rd);
                    }
                    4 => self.cargar_reg(rd, Tam::B32),
                    5 => self.cargar_reg(rd, Tam::B16),
                    6 => self.cargar_reg(rd, Tam::B8),
                    _ => {
                        self.cargar_media(3);
                        self.leer(l::VAL);
                        self.a_reg(rd);
                    }
                }
                Paso::Sigue
            }
            6..=8 => {
                let (tam, esc) = [(Tam::B32, 2), (Tam::B8, 0), (Tam::B16, 1)][(op >> 12) as usize - 6];
                self.reg(rs);
                self.con(w::SUMA, imm5 << esc);
                self.poner(l::DIR);
                if op & 0x800 != 0 { self.cargar_reg(rd, tam) } else { self.guardar_reg(rd, tam) }
                Paso::Sigue
            }
            9 => {
                self.reg(13);
                self.con(w::SUMA, (op & 0xFF) << 2);
                self.poner(l::DIR);
                if op & 0x800 != 0 { self.cargar_reg(r8, Tam::B32) } else { self.guardar_reg(r8, Tam::B32) }
                Paso::Sigue
            }
            10 => {
                let imm = (op & 0xFF) << 2;
                if op & 0x800 != 0 {
                    self.reg(13);
                    self.con(w::SUMA, imm);
                } else {
                    self.num((self.r15 & !3).wrapping_add(imm));
                }
                self.a_reg(r8);
                Paso::Sigue
            }
            11 if op & 0x0F00 == 0 => {
                self.reg(13);
                self.con(if op & 0x80 != 0 { w::RESTA } else { w::SUMA }, (op & 0x7F) << 2);
                self.a_reg(13);
                Paso::Sigue
            }
            11 if op & 0x0600 == 0x0400 => {
                // PUSH (con r14) y POP (con r15)
                let carga = op & 0x800 != 0;
                let lista = op & 0xFF | if op & 0x100 == 0 { 0 } else if carga { 0x8000 } else { 0x4000 };
                if lista == 0 {
                    return Paso::Sigue;
                }
                let bytes = 4 * lista.count_ones();
                if carga {
                    self.varios_con_base(13, lista, true, true, 0, bytes);
                } else {
                    let menos = 0u32.wrapping_sub(bytes);
                    self.varios_con_base(13, lista, false, true, menos, menos);
                }
                if lista & 0x8000 != 0 {
                    return self.saltar_a_x(self.v5);
                }
                Paso::Sigue
            }
            11 => Paso::Sigue,
            12 => {
                let lista = op & 0xFF;
                if lista == 0 {
                    return Paso::No;
                }
                self.varios_con_base(r8, lista, op & 0x800 != 0, true, 0, 4 * lista.count_ones());
                Paso::Sigue
            }
            13 => match op >> 8 & 15 {
                15 => Paso::No,
                14 => Paso::Sigue,
                c => {
                    self.condicion(c);
                    self.si();
                    self.desvios += 1;
                    self.saltar_fijo(self.r15.wrapping_add((((op & 0xFF) as u8 as i8 as i32) << 1) as u32), false);
                    self.fin();
                    Paso::Sigue
                }
            },
            _ => {
                let bajo = (op & 0x7FF) << 1;
                match op >> 11 & 3 {
                    0 => self.saltar_fijo(self.r15.wrapping_add(((((op & 0x7FF) << 21) as i32) >> 20) as u32), true),
                    2 => {
                        let v = self.r15.wrapping_add(((((op & 0x7FF) << 21) as i32) >> 9) as u32);
                        self.num(v);
                        self.a_reg(14);
                        self.r14_fijo = Some(v);
                        Paso::Sigue
                    }
                    n if n == 3 || self.v5 => {
                        // segunda mitad de BL (sigue en THUMB) o de BLX (pasa a ARM)
                        let vuelta = self.r15.wrapping_sub(2) | 1;
                        if let (3, Some(b)) = (n, r14) {
                            self.num(vuelta);
                            self.a_reg(14);
                            return self.saltar_fijo(b.wrapping_add(bajo), true);
                        }
                        self.reg(14);
                        self.con(w::SUMA, bajo);
                        if n == 1 {
                            self.con(w::Y, !3);
                        }
                        self.poner(l::X);
                        self.num(vuelta);
                        self.a_reg(14);
                        self.saltar_a_x(n == 1)
                    }
                    _ => Paso::Sigue,
                }
            }
        }
    }

    fn cargar_reg(&mut self, rd: u32, tam: Tam) {
        if tam == Tam::B16 {
            self.cargar_media(1);
        } else {
            self.cargar(tam, false);
        }
        self.leer(l::VAL);
        if tam == Tam::B32 {
            self.leer(l::DIR);
            self.con(w::IZQ, 3);
            self.op(w::ROTAR);
        }
        self.a_reg(rd);
    }
    fn guardar_reg(&mut self, rd: u32, tam: Tam) {
        self.reg(rd);
        self.poner(l::VAL);
        self.guardar(tam);
    }

    fn alu_thumb(&mut self, codigo: u32, rd: u32, rs: u32) -> Paso {
        match codigo {
            2 | 3 | 4 | 7 => {
                self.reg(rs);
                self.con(w::Y, 0xFF);
                self.poner(l::Y);
                self.reg(rd);
                self.poner(l::OP2);
                self.desplazar_variable([0, 0, 0, 1, 2, 0, 0, 3][codigo as usize], true);
                self.alu(13, true, true);
                self.leer(l::X);
                self.a_reg(rd);
                Paso::Sigue
            }
            13 => {
                self.reg(rd);
                self.reg(rs);
                self.op(w::POR);
                self.dejar(l::X);
                self.a_reg(rd);
                self.nz(l::X);
                Paso::Sigue
            }
            _ => {
                if codigo == 9 { self.num(0) } else { self.reg(rd) }
                self.poner(l::DIR);
                self.reg(rs);
                self.poner(l::OP2);
                // numeración de THUMB → la de ARM (NEG es 0 - Rs)
                let arm = [0, 1, 0, 0, 0, 5, 6, 0, 8, 2, 10, 11, 12, 0, 14, 15][codigo as usize];
                self.alu_a(arm, if (8..=11).contains(&codigo) && codigo != 9 { None } else { Some(rd) })
            }
        }
    }

    /// Operaciones con los 16 registros, BX y BLX.
    fn altos_thumb(&mut self, op: u32) -> Paso {
        let rd = op & 7 | op >> 4 & 8;
        let rs = op >> 3 & 15;
        match op >> 8 & 3 {
            1 => {
                self.reg(rd);
                self.poner(l::DIR);
                self.reg(rs);
                self.poner(l::OP2);
                self.alu_a(10, None)
            }
            3 => {
                self.reg(rs);
                self.poner(l::X);
                if self.v5 && op & 0x80 != 0 {
                    self.num(self.r15.wrapping_sub(2) | 1);
                    self.a_reg(14);
                }
                self.saltar_a_x(true)
            }
            n => {
                self.reg(rs);
                if n == 0 {
                    self.reg(rd);
                    self.op(w::SUMA);
                }
                if rd == 15 {
                    self.poner(l::X);
                    return self.saltar_a_x(false);
                }
                self.a_reg(rd);
                Paso::Sigue
            }
        }
    }
}

/// Corre la traza `fun` (posición en la tabla del módulo) y devuelve cuántas instrucciones hizo.
#[inline(always)]
pub fn correr(fun: u32, s: &mut Sistema, c: &mut Cpu, quedan: u32) -> u32 {
    s.jit.salir = false;
    // en WebAssembly un puntero a función es su posición en la tabla; `fun` lo puso ahí el módulo generado
    let f: extern "C" fn(*mut Sistema, *mut Cpu, u32) -> u32 = unsafe { std::mem::transmute(fun as usize) };
    f(s, c, quedan)
}

// ---------------------------------------------------------------- lo que las trazas le piden al motor
/// Accesos que no son memoria plana. Los registros de hardware (0x04......) obligan a salir de la traza después.
macro_rules! ayudas {
    ($bus:ident, $l8:ident $l16:ident $l32:ident $e8:ident $e16:ident $e32:ident) => {
        ayudas!(@leer $bus, $l8 leer8, $l16 leer16, $l32 leer32);
        ayudas!(@escribir $bus, $e8 escribir8 u8, $e16 escribir16 u16, $e32 escribir32 u32);
    };
    (@leer $bus:ident, $($f:ident $m:ident),*) => {
        $(
            /// # Safety
            /// `s` es el sistema que la traza recibió como parámetro.
            #[cfg_attr(target_arch = "wasm32", no_mangle)]
            pub unsafe extern "C" fn $f(s: *mut Sistema, a: u32) -> u32 {
                (*s).jit.salir |= a >> 24 == 4;
                crate::sistema::$bus(&mut *s).$m(a) as u32
            }
        )*
    };
    (@escribir $bus:ident, $($f:ident $m:ident $t:ty),*) => {
        $(
            /// # Safety
            /// `s` es el sistema que la traza recibió como parámetro.
            #[cfg_attr(target_arch = "wasm32", no_mangle)]
            pub unsafe extern "C" fn $f(s: *mut Sistema, a: u32, v: u32) {
                (*s).jit.salir |= a >> 24 == 4;
                crate::sistema::$bus(&mut *s).$m(a, v as $t);
            }
        )*
    };
}
ayudas!(Bus9, jit9_leer8 jit9_leer16 jit9_leer32 jit9_escribir8 jit9_escribir16 jit9_escribir32);
ayudas!(Bus7, jit7_leer8 jit7_leer16 jit7_leer32 jit7_escribir8 jit7_escribir16 jit7_escribir32);
