use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    n.depurar = true;
    n.parar_en = Some(u32::from_str_radix(&a[2], 16).unwrap());
    for _ in 0..600 { n.cuadro(); if n.parada { break; } }
    println!("{} llamadas", n.llamadas.len());
    let ini: usize = a.get(3).map_or(0, |s| s.parse().unwrap());
    let cnt: usize = a.get(4).map_or(80, |s| s.parse().unwrap());
    for (t, d, f) in n.llamadas.iter().skip(ini).take(cnt) { println!("cuadro {:2} {:08x} -> {:08x}", f, d, t); }
}
