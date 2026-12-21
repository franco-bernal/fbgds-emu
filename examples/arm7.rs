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
    n.depurar = true;
    for _ in 0..3 { n.cuadro(); }
    let mut u: Vec<u32> = n.anillo7.iter().copied().collect(); u.sort(); u.dedup();
    println!("pcs7 ({}): {:x?}", u.len(), &u[..u.len().min(60)]);
    println!("pc7={:08x} cpsr7={:x} regs7={:x?}", n.c7.r[15], n.c7.cpsr, n.c7.r);
    std::fs::write("/tmp/ds-ram.bin", &n.sis.ram).unwrap();
    std::fs::write("/tmp/ds-wram7.bin", &n.sis.wram7).unwrap();
}
