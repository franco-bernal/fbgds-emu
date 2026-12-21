use ds_core::nds::Nds;
// rastro ROM total desde pc_inicio pc_fin n : muestra las instrucciones entre el n-ésimo paso por pc_inicio y el siguiente pc_fin
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let total: u32 = a[2].parse().unwrap();
    let desde: u32 = a[3].parse().unwrap();
    let ini: u32 = u32::from_str_radix(&a[4], 16).unwrap();
    let fin: u32 = u32::from_str_radix(&a[5], 16).unwrap();
    let nth: u32 = a[6].parse().unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    let mut hits = 0;
    let mut fase = 0;
    for f in 0..total {
        if f == desde { n.depurar = true; n.parar_en = Some(ini); }
        let k = f.saturating_sub(1200);
        n.teclas(if f >= 1200 && k % 120 < 8 { 1 } else { 0 });
        for _ in 0..40 {
            n.cuadro();
            if !n.parada { break; }
            if fase == 0 {
                hits += 1;
                n.parada = false;
                if hits == nth { fase = 1; n.parar_en = Some(fin); } else { n.parar_en = Some(ini); }
            } else {
                println!("hit {} en cuadro {}", hits, f);
                let todo: Vec<_> = n.anillo9.iter().collect();
                let p = todo.iter().rposition(|x| x.0 == ini).unwrap_or(0);
                let v: Vec<_> = todo[p..].to_vec();
                for (pc, r, op) in v.iter() { println!("{:08x} {:08x} r0={:x} r1={:x} r2={:x} r3={:x} r4={:x} lr={:x}", pc, op, r[0], r[1], r[2], r[3], r[4], r[14]); }
                return;
            }
        }
    }
    println!("sin parada, hits={}", hits);
}
