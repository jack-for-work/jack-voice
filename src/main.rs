use std::io::{self, BufReader, BufWriter};
use std::process::ExitCode;

fn main() -> ExitCode {
    jack_voice_engine::install_panic_hook();
    let input = BufReader::new(io::stdin().lock());
    let output = BufWriter::new(io::stdout());
    let result = jack_voice_engine::Engine::new()
        .and_then(|engine| jack_voice_engine::serve(input, output, engine).map_err(Into::into));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("jack-voice: {error:#}");
            ExitCode::FAILURE
        }
    }
}
