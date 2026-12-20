use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    n.depurar = true;
    let cuadros: u32 = a[2].parse().unwrap();
    for _ in 0..cuadros { n.cuadro(); }
    let mut h = std::collections::BTreeMap::new();
    for pc in n.anillo7.iter() { *h.entry(pc & !0x1f).or_insert(0u32) += 1; }
    for (k, v) in h { println!("{:08x} {}", k, v); }
}
