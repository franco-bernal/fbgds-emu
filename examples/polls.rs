use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let total: u32 = a[2].parse().unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    for f in 0..total {
        let k = f.saturating_sub(1200);
        n.teclas(if f >= 1200 && k % 120 < 8 { 1 } else { 0 });
        n.cuadro();
    }
    n.sis.traza = Some(Default::default());
    n.depurar = true;
    for _ in 0..5 { n.cuadro(); }
    let mut v: Vec<_> = n.sis.traza.take().unwrap().into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    for ((p, a, w), c) in v.iter().take(14) { println!("ARM{} {} {:08x} x{}", if *p == 0 { 9 } else { 7 }, if *w { "W" } else { "R" }, a, c); }
    let mut u: Vec<u32> = n.anillo9.iter().map(|x| x.0).collect(); u.sort(); u.dedup();
    println!("pcs9: {:x?}", u);
}
