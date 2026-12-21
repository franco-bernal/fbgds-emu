use ds_core::nds::Nds;
// uso: juega ROM salida_prefijo  "cuadro:mascara,cuadro:mascara,..." total
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    let mut ev: Vec<(u32, u16)> = a[3].split(',').filter(|s| !s.is_empty()).map(|s| { let (f, m) = s.split_once(':').unwrap(); (f.parse().unwrap(), m.parse().unwrap()) }).collect();
    ev.sort();
    let total: u32 = a[4].parse().unwrap();
    let cada: u32 = a.get(5).map_or(0, |s| s.parse().unwrap());
    let mut k = 0;
    for f in 0..total {
        while k < ev.len() && ev[k].0 <= f { n.teclas(ev[k].1); k += 1; }
        let hasta: u32 = std::env::var("TOQUE_HASTA").ok().and_then(|v| v.parse().ok()).unwrap_or(u32::MAX);
        if std::env::var("TOQUE").is_ok() && f < hasta { let (tx, ty) = std::env::var("TOQUE").unwrap().split_once(',').map(|(a, b)| (a.parse().unwrap_or(128), b.parse().unwrap_or(96))).unwrap_or((128, 96)); n.toque(if f % 120 < std::env::var("TOQUE_LEN").ok().and_then(|v| v.parse().ok()).unwrap_or(10) { Some((tx, ty)) } else { None }); }
        if let Ok(lista) = std::env::var("TOQUES") {
            // "frame:x:y,frame:x:y": pulso de 10 cuadros en cada uno
            for it in lista.split(',') {
                let v: Vec<u32> = it.split(':').filter_map(|x| x.parse().ok()).collect();
                if v.len() == 3 && f >= v[0] && f < v[0] + 10 { n.toque(Some((v[1] as u16, v[2] as u16))); }
                else if v.len() == 3 && f == v[0] + 10 { n.toque(None); }
            }
        }
        if std::env::var("ALT").is_ok() { n.sis.sin_dibujo = f % 2 == 0; }
        n.cuadro();
        if cada > 0 && f % cada == cada - 1 || f == total - 1 {
            let mut out = Vec::new();
            for px in n.imagen_superior().iter().chain(n.imagen_inferior().iter()) { out.extend_from_slice(&px.to_le_bytes()); }
            std::fs::write(format!("{}_{}.raw", a[2], f + 1), out).unwrap();
        }
    }
}
