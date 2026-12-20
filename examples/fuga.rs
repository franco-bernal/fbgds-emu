use ds_core::nds::Nds;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    n.depurar = true;
    for f in 0..400 { n.cuadro(); if n.parada { println!("parada en cuadro {}", f); break; } }
    {
        let (pc, r, _) = n.anillo9.iter().rev().nth(5).unwrap();
        println!("en {:08x}: r4={:x} r5={:x} r6={:x}", pc, r[4], r[5], r[6]);
        use ds_core::Bus;
        let mut b = ds_core::sistema::Bus9(&mut n.sis);
        for i in 0..8u32 { println!("  [r5+{}] = {:08x}", i*4, b.leer32(r[5] + i*4)); }
    }
    for (pc, r, op) in n.anillo9.iter().rev().take(14).collect::<Vec<_>>().into_iter().rev() {
        println!("{:08x} op={:08x} r0={:x} r1={:x} r2={:x} r3={:x} sp={:x} lr={:x}", pc, op, r[0], r[1], r[2], r[3], r[13], r[14]);
    }
}
