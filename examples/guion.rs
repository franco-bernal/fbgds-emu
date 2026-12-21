use ds_core::nds::Nds;
// uso: guion ROM archivo_comandos dir_salida   (r cuadros mascara | p mascara veces periodo | t x y cuadros | alt N | s nombre)
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    let txt = std::fs::read_to_string(&a[2]).unwrap();
    let mut f = 0u32;
    let mut alt = 0u32;
    let mut correr = |n: &mut Nds, k: u32, f: &mut u32, alt: u32| {
        for _ in 0..k {
            n.sis.sin_dibujo = match alt { 2 => *f % 2 == 0, 3 => *f % 3 == 1, _ => false };
            n.cuadro();
            *f += 1;
        }
    };
    for linea in txt.lines() {
        let v: Vec<&str> = linea.split_whitespace().collect();
        if v.is_empty() { continue; }
        let num = |i: usize| -> u32 { v.get(i).and_then(|x| x.parse().ok()).unwrap_or(0) };
        match v[0] {
            "r" => { n.teclas(num(2) as u16); correr(&mut n, num(1), &mut f, alt); n.teclas(0); }
            "p" => { for _ in 0..num(2) { n.teclas(num(1) as u16); correr(&mut n, 6, &mut f, alt); n.teclas(0); correr(&mut n, num(3).max(7) - 6, &mut f, alt); } }
            "t" => { n.toque(Some((num(1) as u16, num(2) as u16))); correr(&mut n, num(3).max(1), &mut f, alt); n.toque(None); correr(&mut n, 4, &mut f, alt); }
            "alt" => alt = num(1),
            "s" => {
                let mut out = Vec::new();
                for px in n.imagen_superior().iter().chain(n.imagen_inferior().iter()) { out.extend_from_slice(&px.to_le_bytes()); }
                std::fs::write(format!("{}/{}.raw", a[3], v[1]), out).unwrap();
            }
            _ => {}
        }
    }
    println!("cuadros: {}", f);
}
