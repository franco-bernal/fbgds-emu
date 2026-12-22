//! Estados guardados: una foto completa de la consola, para volver a ese instante.
//!
//! Cada campo se guarda con su nombre y su largo. Así un estado sigue sirviendo aunque una versión nueva del motor agregue, quite
//! o reordene campos: los desconocidos se saltan y los que faltan conservan su valor. Lo que no es estado del juego (la ROM, la
//! imagen, las tablas de acceso rápido, el código traducido) no se guarda: se vuelve a armar al cargar.

use crate::nds::Nds;
use std::collections::VecDeque;

const MARCA: &[u8; 8] = b"FBGDS\0\0\x01";

/// Lee de una porción de bytes; `None` si se acaban.
pub struct Lector<'a>(&'a [u8]);

impl<'a> Lector<'a> {
    fn tomar(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.tomar(4)?.try_into().ok()?))
    }
}

/// Lo que se puede guardar en un estado.
pub trait Guardable: Sized {
    fn guardar(&self, s: &mut Vec<u8>);
    /// Reemplaza el valor por el guardado. `None` si los datos no alcanzan.
    fn cargar(&mut self, l: &mut Lector) -> Option<()>;
    // las listas de bytes van de una vez; el resto, elemento por elemento
    fn guardar_varios(v: &[Self], s: &mut Vec<u8>) {
        v.iter().for_each(|x| x.guardar(s));
    }
    fn cargar_varios(v: &mut [Self], l: &mut Lector) -> Option<()> {
        v.iter_mut().try_for_each(|x| x.cargar(l))
    }
}

macro_rules! numeros {
    ($($t:ty),*) => {
        $(impl Guardable for $t {
            fn guardar(&self, s: &mut Vec<u8>) {
                s.extend_from_slice(&self.to_le_bytes());
            }
            fn cargar(&mut self, l: &mut Lector) -> Option<()> {
                *self = <$t>::from_le_bytes(l.tomar(std::mem::size_of::<$t>())?.try_into().ok()?);
                Some(())
            }
        })*
    };
}
numeros!(u16, i16, u32, i32, u64, f32, f64);

impl Guardable for u8 {
    fn guardar(&self, s: &mut Vec<u8>) {
        s.push(*self);
    }
    fn cargar(&mut self, l: &mut Lector) -> Option<()> {
        *self = l.tomar(1)?[0];
        Some(())
    }
    fn guardar_varios(v: &[u8], s: &mut Vec<u8>) {
        s.extend_from_slice(v);
    }
    fn cargar_varios(v: &mut [u8], l: &mut Lector) -> Option<()> {
        v.copy_from_slice(l.tomar(v.len())?);
        Some(())
    }
}
impl Guardable for bool {
    fn guardar(&self, s: &mut Vec<u8>) {
        s.push(*self as u8);
    }
    fn cargar(&mut self, l: &mut Lector) -> Option<()> {
        *self = l.tomar(1)?[0] != 0;
        Some(())
    }
}
// en el navegador `usize` es de 32 bits y en el escritorio de 64: se guarda siempre igual
impl Guardable for usize {
    fn guardar(&self, s: &mut Vec<u8>) {
        (*self as u32).guardar(s);
    }
    fn cargar(&mut self, l: &mut Lector) -> Option<()> {
        *self = l.u32()? as usize;
        Some(())
    }
}
impl<T: Guardable, const N: usize> Guardable for [T; N] {
    fn guardar(&self, s: &mut Vec<u8>) {
        T::guardar_varios(self, s);
    }
    fn cargar(&mut self, l: &mut Lector) -> Option<()> {
        T::cargar_varios(self, l)
    }
}
impl<T: Guardable + Default + Clone> Guardable for Vec<T> {
    fn guardar(&self, s: &mut Vec<u8>) {
        self.len().guardar(s);
        T::guardar_varios(self, s);
    }
    fn cargar(&mut self, l: &mut Lector) -> Option<()> {
        let n = l.u32()? as usize;
        if n > l.0.len() {
            return None; // cada elemento ocupa al menos un byte
        }
        // las memorias conservan su lugar: hay tablas que apuntan a ellas
        self.resize(n, T::default());
        T::cargar_varios(self, l)
    }
}
impl<T: Guardable + Default + Clone> Guardable for VecDeque<T> {
    fn guardar(&self, s: &mut Vec<u8>) {
        self.len().guardar(s);
        self.iter().for_each(|x| x.guardar(s));
    }
    fn cargar(&mut self, l: &mut Lector) -> Option<()> {
        let mut v: Vec<T> = Vec::new();
        v.cargar(l)?;
        *self = v.into();
        Some(())
    }
}
impl<T: Guardable + Default> Guardable for Option<T> {
    fn guardar(&self, s: &mut Vec<u8>) {
        self.is_some().guardar(s);
        if let Some(v) = self {
            v.guardar(s);
        }
    }
    fn cargar(&mut self, l: &mut Lector) -> Option<()> {
        let mut hay = false;
        hay.cargar(l)?;
        *self = if hay {
            let mut v = T::default();
            v.cargar(l)?;
            Some(v)
        } else {
            None
        };
        Some(())
    }
}
impl<A: Guardable, B: Guardable> Guardable for (A, B) {
    fn guardar(&self, s: &mut Vec<u8>) {
        self.0.guardar(s);
        self.1.guardar(s);
    }
    fn cargar(&mut self, l: &mut Lector) -> Option<()> {
        self.0.cargar(l)?;
        self.1.cargar(l)
    }
}

/// Resumen de 32 bits de un nombre o de unos datos (FNV-1a).
pub const fn resumen(d: &[u8]) -> u32 {
    let (mut h, mut i) = (0x811C_9DC5u32, 0);
    while i < d.len() {
        h = (h ^ d[i] as u32).wrapping_mul(0x0100_0193);
        i += 1;
    }
    h
}

/// Un campo: nombre resumido, largo y contenido.
pub fn guardar_campo<T: Guardable>(nombre: u32, v: &T, s: &mut Vec<u8>) {
    nombre.guardar(s);
    let en = s.len();
    0u32.guardar(s);
    v.guardar(s);
    let n = (s.len() - en - 4) as u32;
    s[en..en + 4].copy_from_slice(&n.to_le_bytes());
}

/// Hace guardable una estructura con los campos indicados. Va en el mismo archivo que la estructura, por los campos privados.
#[macro_export]
macro_rules! campos {
    ($t:ty { $($c:ident),* $(,)? }) => {
        impl $crate::estado::Guardable for $t {
            fn guardar(&self, s: &mut Vec<u8>) {
                // el largo total permite saltarse la estructura entera
                let en = s.len();
                0u32.guardar(s);
                $($crate::estado::guardar_campo(const { $crate::estado::resumen(stringify!($c).as_bytes()) }, &self.$c, s);)*
                let n = (s.len() - en - 4) as u32;
                s[en..en + 4].copy_from_slice(&n.to_le_bytes());
            }
            fn cargar(&mut self, l: &mut $crate::estado::Lector) -> Option<()> {
                l.cada_campo(|nombre, l| {
                    $(if nombre == const { $crate::estado::resumen(stringify!($c).as_bytes()) } {
                        return self.$c.cargar(l);
                    })*
                    Some(()) // de otra versión del motor: se ignora
                })
            }
        }
    };
}

impl<'a> Lector<'a> {
    pub fn cada_campo(&mut self, mut f: impl FnMut(u32, &mut Lector) -> Option<()>) -> Option<()> {
        let n = self.u32()? as usize;
        let mut dentro = Lector(self.tomar(n)?);
        while !dentro.0.is_empty() {
            let nombre = dentro.u32()?;
            let n = dentro.u32()? as usize;
            f(nombre, &mut Lector(dentro.tomar(n)?))?;
        }
        Some(())
    }
}

impl Nds {
    /// Foto de la consola. Empieza con la marca del formato, el código del juego y un resumen del contenido.
    pub fn guardar_estado(&self) -> Vec<u8> {
        let mut s = Vec::with_capacity(6 << 20);
        s.extend_from_slice(MARCA);
        s.extend_from_slice(self.codigo_juego());
        0u32.guardar(&mut s);
        self.guardar(&mut s);
        let r = resumen(&s[16..]);
        s[12..16].copy_from_slice(&r.to_le_bytes());
        s
    }

    /// Vuelve a un estado guardado. Antes de tocar nada comprueba que sea de este juego y que esté entero.
    pub fn cargar_estado(&mut self, d: &[u8]) -> Result<(), &'static str> {
        if d.len() < 20 || &d[..8] != MARCA {
            return Err("no es un estado de Nintendo DS");
        }
        if &d[8..12] != self.codigo_juego() {
            return Err("el estado es de otro juego");
        }
        if resumen(&d[16..]).to_le_bytes() != d[12..16] {
            return Err("el estado está dañado");
        }
        Guardable::cargar(self, &mut Lector(&d[16..])).ok_or("el estado está incompleto")?;
        self.sis.rearmar();
        Ok(())
    }

    fn codigo_juego(&self) -> &[u8] {
        self.sis.rom.get(0x0C..0x10).unwrap_or(b"????")
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[derive(Default, PartialEq, Debug)]
    struct Vieja {
        a: u32,
        quitado: Vec<u16>,
        b: [u8; 3],
    }
    crate::campos!(Vieja { a, quitado, b });

    #[derive(Default, PartialEq, Debug)]
    struct Nueva {
        b: [u8; 3],
        agregado: u32,
        a: u32,
    }
    crate::campos!(Nueva { b, agregado, a });

    /// Un estado de una versión anterior sirve aunque el motor haya quitado, agregado o reordenado campos.
    #[test]
    fn sobrevive_a_otra_version() {
        let mut s = Vec::new();
        Vieja { a: 7, quitado: vec![1, 2, 3], b: [4, 5, 6] }.guardar(&mut s);
        let mut n = Nueva { agregado: 99, ..Nueva::default() };
        n.cargar(&mut Lector(&s)).unwrap();
        assert_eq!(n, Nueva { b: [4, 5, 6], agregado: 99, a: 7 });
    }

    #[test]
    fn datos_cortados_no_se_aceptan() {
        let mut s = Vec::new();
        Vieja { a: 7, quitado: vec![1, 2, 3], b: [4, 5, 6] }.guardar(&mut s);
        for n in 0..s.len() {
            assert!(Vieja::default().cargar(&mut Lector(&s[..n])).is_none());
        }
    }
}
