fn main() {
    let a: Vec<String> = std::env::args().collect();
    let c = cf_altium::ole::Compound::read(std::path::Path::new(&a[1])).unwrap();
    let d = c.stream(&a[2]).unwrap();
    let n = u32::from_le_bytes(d[0..4].try_into().unwrap()) as usize;
    let s = String::from_utf8_lossy(&d[4..4 + n]).to_string();
    for p in s.split('|') {
        if a[3..].iter().any(|k| p.starts_with(k.as_str())) { println!("{p}"); }
    }
}
