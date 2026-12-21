use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    n.sis.traza = Some(Default::default());
    for _ in 0..400 { n.cuadro(); }
    let mut v: Vec<_> = n.sis.traza.take().unwrap().into_iter().collect();
    v.sort_by_key(|x| x.0.1);
    for ((p, a, w), c) in v.iter().filter(|x| matches!(x.0.1, 0x04000040..=0x040001FF) ) { println!("ARM{} {} {:08x} x{}", if *p == 0 { 9 } else { 7 }, if *w { "W" } else { "R" }, a, c); }
}
