use ds_core::nds::Nds;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    for _ in 0..100 { n.cuadro(); }
    n.sis.traza = Some(Default::default());
    for _ in 0..10 { n.cuadro(); }
    let mut v: Vec<_> = n.sis.traza.take().unwrap().into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    for ((p, a, w), c) in v.iter().take(60) { println!("ARM{} {} {:08x} x{}", if *p == 0 { 9 } else { 7 }, if *w { "W" } else { "R" }, a, c); }
}
