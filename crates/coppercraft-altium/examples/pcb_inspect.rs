//! Print a summary of a PcbDoc: `cargo run -p coppercraft-altium --example pcb_inspect -- FILE`.
//! Prints counts and statistics only, never design content.
use coppercraft_altium::pcb::{Data, PcbDoc};

fn main() {
    let path = std::env::args().nth(1).expect("usage: pcb_inspect FILE");
    let doc = PcbDoc::read(std::path::Path::new(&path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    println!("{}", doc.summary());
    println!("streams decoded: {}", doc.streams.len());
    for (name, d) in &doc.streams {
        let tail = d.tail_len();
        if tail > 0 {
            let what = if matches!(d, Data::Opaque(_)) { "opaque" } else { "unframed tail" };
            println!("  {name}: {} records, {tail} bytes {what}", d.record_count());
        }
    }
}
