use rfd::{MessageButtons, MessageDialog, MessageLevel};
use vox_engine::cli::CliOptions;

const DIALOG_TITLE: &str = "O Vox não pôde abrir";

pub(super) fn show_startup_failure(cli: &CliOptions, message: &str) {
    if runs_unattended(cli) {
        return;
    }
    MessageDialog::new()
        .set_level(MessageLevel::Error)
        .set_title(DIALOG_TITLE)
        .set_description(message)
        .set_buttons(MessageButtons::Ok)
        .show();
}

fn runs_unattended(cli: &CliOptions) -> bool {
    cli.replay_path.is_some() || cli.bench_enabled || cli.tracy_headless
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automated_runs_never_wait_for_a_dialog() {
        assert!(!runs_unattended(&CliOptions::default()));
        for arguments in [
            ["--replay", "teste.jsonl"].as_slice(),
            ["--tracy-headless"].as_slice(),
        ] {
            let options =
                CliOptions::parse_from_args(arguments.iter().map(|argument| argument.to_string()))
                    .expect("flags validas");
            assert!(runs_unattended(&options), "{arguments:?}");
        }
    }
}
