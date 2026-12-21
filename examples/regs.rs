use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let total: u32 = a[2].parse().unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    for f in 0..total {
        let k = f.saturating_sub(1200);
        n.teclas(if f >= 1200 && k % 120 < 8 { 1 } else { 0 });
        if f == 1200 { n.toque(Some((120, 56))); } else if f == 1210 { n.toque(None); }
        n.cuadro();
    }
    let r = |o: usize| n.sis.io9[o] as u32 | (n.sis.io9[o + 1] as u32) << 8;
    for m in 0..2 {
        let b = m * 0x1000;
        println!("motor {}: DISPCNT={:04x}{:04x} BLDCNT={:04x} BLDALPHA={:04x} BLDY={:04x} WININ={:04x} WINOUT={:04x} MBRIGHT={:04x}", m, r(b + 2), r(b), r(b + 0x50), r(b + 0x52), r(b + 0x54), r(b + 0x48), r(b + 0x4A), r(b + 0x6C));
    }
}
