//! Print record type counts and the first designators of a SchDoc:
//! `cargo run -p coppercraft-altium --example sch_inspect -- FILE`.
use coppercraft_altium::sch::SchDoc;

fn main() {
    let path = std::env::args().nth(1).expect("a SchDoc file");
    let doc = SchDoc::read(std::path::Path::new(&path)).unwrap();
    let s = doc.summary();
    println!("{} object records", doc.objects().len());
    for (kind, n) in &s.counts {
        println!("{n:>7}  {kind:?}");
    }
    println!("{} components; first 10:", s.components.len());
    for c in s.components.iter().take(10) {
        println!("  {:<8} {:<30} parts={}", c.designator, c.lib_reference, c.part_count);
    }
}
