use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    n.depurar = true;
    for _ in 0..300 { n.cuadro(); }
    let v: Vec<u32> = n.anillo7.iter().cloned().collect();
    let i = v.len() - 1;
    println!("primer pc bajo en índice {} de {}", i, v.len());
    for p in &v[i.saturating_sub(40)..(i+4).min(v.len())] { print!("{:08x} ", p); }
    println!();
    println!("r7: {:x?} cpsr={:x}", n.c7.r, n.c7.cpsr);
}
