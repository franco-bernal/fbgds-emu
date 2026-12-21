use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    for f in 0..400 { n.cuadro(); if f % 50 == 0 { println!("f{} lecturas={}", f, n.sis.cart_cuenta); } }
    println!("ultimas: {:x?}", n.sis.cart_log.iter().rev().take(20).collect::<Vec<_>>());
}
