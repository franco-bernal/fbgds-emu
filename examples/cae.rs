use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    n.depurar = true;
    n.parar_en = Some(0xffff0000);
    for _ in 0..300 { n.cuadro(); if n.parada { break; } }
    println!("parada={} cuadro={}", n.parada, n.cuadros);
    for (pc, r, _) in n.anillo9.iter().rev().take(600).collect::<Vec<_>>().into_iter().rev() { println!("pc={:08x} r0={:x} r1={:x} lr={:x} sp={:x} r2={:x} r3={:x} r4={:x}", pc, r[0], r[1], r[14], r[13], r[2], r[3], r[4]); }
}
