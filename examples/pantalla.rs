use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    let cuadros: u32 = a[2].parse().unwrap();
    for _ in 0..cuadros { n.cuadro(); }
    let mut out = Vec::new();
    for px in n.imagen_superior().iter().chain(n.imagen_inferior().iter()) { out.extend_from_slice(&px.to_le_bytes()); }
    std::fs::write(&a[3], out).unwrap();
}
