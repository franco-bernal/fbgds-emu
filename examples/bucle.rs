use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    for _ in 0..350 { n.cuadro(); }
    n.depurar = true;
    n.cuadro();
    let mut pcs: Vec<u32> = n.anillo9.iter().map(|x| x.0).collect();
    pcs.dedup();
    let mut u: Vec<u32> = pcs.clone(); u.sort(); u.dedup();
    println!("{} pcs distintos: {:x?}", u.len(), u);
    println!("ultimos regs: {:x?}", n.anillo9.back().map(|x| x.1));
    std::fs::write("/tmp/ds-ram.bin", &n.sis.ram).unwrap();
}
