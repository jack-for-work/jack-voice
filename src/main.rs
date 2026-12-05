use std::io::{self, BufReader, BufWriter};
use std::process::ExitCode;

fn main() -> ExitCode {
    let input = BufReader::new(io::stdin().lock());
    let output = BufWriter::new(io::stdout());
    match jack_voice_engine::serve(input, output, jack_voice_engine::Engine::default()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("jack-voice: {error}");
            ExitCode::FAILURE
        }
    }
}
