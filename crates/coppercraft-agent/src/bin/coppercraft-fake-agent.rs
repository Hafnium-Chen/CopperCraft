//! The scripted agent of `coppercraft_agent::fake` as a program, for tests of the process side.
//! With `helper` it starts a child of its own first and writes that child's id to the file named.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [mode, file] = &args[..]
        && mode == "helper"
    {
        let child = std::process::Command::new("sleep").arg("60").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).spawn();
        let _ = std::fs::write(file, child.map(|c| c.id().to_string()).unwrap_or_default());
    }
    if args.first().is_some_and(|a| a == "crash") {
        eprintln!("Cannot find module 'x'");
        return;
    }
    let signed_out = args.first().is_some_and(|a| a == "signed-out");
    coppercraft_agent::fake::serve(std::io::stdin().lock(), std::io::stdout().lock(), signed_out, |tool, input| Ok(format!("{tool} ran with {input}")));
}
