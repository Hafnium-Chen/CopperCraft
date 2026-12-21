//! List the streams of an Altium file: `cargo run -p coppercraft-altium --example streams -- FILE`.
fn main() {
    let path = std::env::args().nth(1).expect("a file");
    let c = coppercraft_altium::ole::Compound::read(std::path::Path::new(&path)).unwrap();
    for s in &c.streams {
        println!("{:>9}  {}", s.data.len(), s.path);
    }
}
