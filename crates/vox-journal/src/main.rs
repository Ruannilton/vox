use std::env;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use vox_journal::{
    JournalReader, ReportFilters, separate_subjects, write_list, write_state, write_text,
    write_timeline,
};

const USAGE: &str = "uso: vox-journal <comando> <pasta|arquivo.vjl> [opções]

comandos:
  list      sujeitos, registros, primeiro e último tick, tamanho
  text      mudanças de cada sujeito (--output <pasta> grava um .txt por sujeito)
  timeline  todos os sujeitos em ordem de sequência (--output <arquivo>)
  state     estado completo de cada sujeito no fim do tick (--tick <n>)
  separate  grava um .vjl por sujeito quando o jogo não fechou normalmente

opções:
  --subject <texto>    filtra por tipo/nome (pode repetir)
  --field <texto>      filtra pelo nome do campo
  --from-tick <n>      primeiro tick mostrado
  --to-tick <n>        último tick mostrado
  --max-cells <n>      células por campo e registro (padrão 64; 0 = tudo)
  --output <caminho>   destino de text e timeline
  --tick <n>           tick consultado por state";

enum Command {
    List,
    Text,
    Timeline,
    State(u64),
    Separate,
}

struct Arguments {
    command: Command,
    input: PathBuf,
    output: Option<PathBuf>,
    filters: ReportFilters,
}

fn main() -> ExitCode {
    let raw: Vec<String> = env::args().skip(1).collect();
    if raw
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let arguments = match parse(raw) {
        Ok(arguments) => arguments,
        Err(message) => {
            eprintln!("erro: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(arguments) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            eprintln!("erro: {error}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}

fn run(arguments: Arguments) -> io::Result<()> {
    if matches!(arguments.command, Command::Separate) {
        let separated = separate_subjects(&arguments.input)?;
        println!("{separated} sujeitos separados");
        return Ok(());
    }
    let reader = JournalReader::open(&arguments.input)?;
    let filters = &arguments.filters;
    let mut output: Box<dyn Write> = match (&arguments.command, &arguments.output) {
        (Command::Timeline, Some(path)) => Box::new(BufWriter::new(File::create(path)?)),
        _ => Box::new(BufWriter::new(io::stdout().lock())),
    };
    match arguments.command {
        Command::List => write_list(&reader, filters, &mut output),
        Command::Text => write_text(&reader, filters, arguments.output.as_deref(), &mut output),
        Command::Timeline => write_timeline(&reader, filters, &mut output),
        Command::State(tick) => write_state(&reader, tick, filters, &mut output),
        Command::Separate => Ok(()),
    }?;
    output.flush()?;
    for warning in reader.warnings() {
        eprintln!("aviso: {warning}");
    }
    Ok(())
}

fn parse(raw: Vec<String>) -> Result<Arguments, String> {
    let mut filters = ReportFilters::default();
    let mut positional = Vec::new();
    let mut output = None;
    let mut tick = None;
    let mut remaining = raw.into_iter();
    while let Some(argument) = remaining.next() {
        if !argument.starts_with("--") {
            positional.push(argument);
            continue;
        }
        let value = remaining
            .next()
            .ok_or_else(|| format!("falta o valor de {argument}"))?;
        match argument.as_str() {
            "--subject" => filters.subjects.push(value),
            "--field" => filters.field = Some(value),
            "--from-tick" => filters.from_tick = Some(number(&argument, &value)?),
            "--to-tick" => filters.to_tick = Some(number(&argument, &value)?),
            "--max-cells" => filters.max_cells = number(&argument, &value)? as usize,
            "--tick" => tick = Some(number(&argument, &value)?),
            "--output" => output = Some(PathBuf::from(value)),
            _ => return Err(format!("opção desconhecida: {argument}")),
        }
    }
    let [command, input] = <[String; 2]>::try_from(positional)
        .map_err(|_| "informe o comando e a pasta ou o arquivo".to_owned())?;
    let command = match command.as_str() {
        "list" => Command::List,
        "text" => Command::Text,
        "timeline" => Command::Timeline,
        "state" => Command::State(tick.ok_or("state exige --tick <n>")?),
        "separate" => Command::Separate,
        _ => return Err(format!("comando desconhecido: {command}")),
    };
    if tick.is_some() && !matches!(command, Command::State(_)) {
        return Err("--tick só vale para state".to_owned());
    }
    if output.is_some() && !matches!(command, Command::Text | Command::Timeline) {
        return Err("--output só vale para text e timeline".to_owned());
    }
    Ok(Arguments {
        command,
        input: PathBuf::from(input),
        output,
        filters,
    })
}

fn number(option: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|_| format!("{option} espera um número, recebeu {value}"))
}
