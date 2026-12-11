//! Developer aid: `cargo run -p forge-core --example check-tree -- <dir>...` prints each tree's
//! diagnostics without starting a server.

fn main() {
    for dir in std::env::args().skip(1) {
        let checked = forge_core::validate::check(std::path::Path::new(&dir));
        let r = &checked.report;
        println!("{dir}: {} errors, {} warnings, {} notes", r.errors, r.warnings, r.notes);
        for d in &r.diagnostics {
            let at = d.line.map(|l| format!(":{l}")).unwrap_or_default();
            println!(
                "  {:?} {} {}{} {} — {}",
                d.severity, d.rule, d.file, at, d.pointer, d.message
            );
        }
    }
}
