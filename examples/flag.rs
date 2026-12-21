use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let total: u32 = a[2].parse().unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    let mut ant = 9;
    for f in 0..total {
        let k = f.saturating_sub(1200);
        n.teclas(if f >= 1200 && k % 120 < 8 { 1 } else { 0 });
        n.cuadro();
        let v = u32::from_le_bytes([n.sis.ram[0x97e34], n.sis.ram[0x97e35], n.sis.ram[0x97e36], n.sis.ram[0x97e37]]);
        if v != ant { println!("cuadro {} flag={} swaps={}", f, v, n.sis.gx.swaps); ant = v; }
    }
}
