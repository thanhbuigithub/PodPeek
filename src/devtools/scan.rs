/// `--scan [seconds] [file]`: writes every broadcast from nearby Apple headsets to a file, as it arrives.
pub fn run(seconds: u64, file: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let _ = (seconds, file);
    todo!()
}
