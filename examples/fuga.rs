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
    for (pc, r) in n.hist_r5.iter().rev().take(4) { println!("H r5={:x} visto en {:08x} lr={:x} r0={:x} r1={:x}", r[5], pc, r[14], r[0], r[1]); }
    let v: Vec<_> = n.anillo9.iter().collect();
    if let Some(i) = v.iter().position(|x| x.1[5] == 0x23d984c) { for (pc, r, op) in &v[i.saturating_sub(12)..(i+3).min(v.len())] { println!("E {:08x} op={:08x} r0={:x} r1={:x} r2={:x} r3={:x} r5={:x} lr={:x}", pc, op, r[0], r[1], r[2], r[3], r[5], r[14]); } }
    if let Some(i) = v.iter().position(|x| (0x0200_5380..0x0200_53cc).contains(&x.0)) { for (pc, r, op) in &v[i.saturating_sub(25)..=i] { println!("E {:08x} op={:08x} r0={:x} r1={:x} r4={:x} r5={:x} lr={:x}", pc, op, r[0], r[1], r[4], r[5], r[14]); } }
    let mut ant = 0xFFFF_FFFFu32;
    for (pc, r, op) in n.anillo9.iter() { if r[5] != ant { println!("r5 cambia a {:x} en {:08x} (op previo...) op={:08x}", r[5], pc, op); ant = r[5]; } }
    for (pc, r, op) in n.anillo9.iter().rev().take(60).collect::<Vec<_>>().into_iter().rev() {
        println!("{:08x} op={:08x} r0={:x} r1={:x} r2={:x} r3={:x} sp={:x} lr={:x}", pc, op, r[0], r[1], r[2], r[3], r[13], r[14]);
    }
}
