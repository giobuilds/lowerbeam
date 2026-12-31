//! `llama fit-params`, matching Electron's `fit.ts`.

use crate::probe::capture_from;
use crate::types::{BinaryInfo, FitSuggestion};

pub fn fit_params(binary: &BinaryInfo, model_path: &str) -> Option<FitSuggestion> {
    if binary.kind != "unified" || binary.path.is_empty() {
        return None;
    }
    let out = capture_from(
        crate::graphics::command(binary, &binary.path),
        &["fit-params".into(), "--model".into(), model_path.into()],
    )
    .ok()?;
    parse_fit_output(&out)
}

pub fn parse_fit_output(text: &str) -> Option<FitSuggestion> {
    let line = text
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('-'))
        .last()?;
    let context_size = flag_number(line, "-c");
    let gpu_layers = flag_signed(line, "-ngl");
    Some(FitSuggestion {
        context_size,
        gpu_layers,
        raw: line.to_string(),
    })
}

fn flag_number(line: &str, flag: &str) -> Option<i64> {
    let mut parts = line.split_whitespace();
    while let Some(part) = parts.next() {
        if part == flag {
            return parts.next()?.parse().ok();
        }
    }
    None
}

fn flag_signed(line: &str, flag: &str) -> Option<i64> {
    flag_number(line, flag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fitted_arguments() {
        let fit = parse_fit_output("log\n-c 32768 -ngl -1\n").unwrap();
        assert_eq!(fit.context_size, Some(32768));
        assert_eq!(fit.gpu_layers, Some(-1));
    }
}
