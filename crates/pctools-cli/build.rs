include!("../../build/winres.rs");

fn main() {
    embed(Path::new("../../assets/pctools.ico"), "PC Tools command line", "pctools-cli.exe");
}
