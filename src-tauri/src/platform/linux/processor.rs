//! What the processor is called, from `/proc/cpuinfo`.

use std::fs;

/// None where it is not said, as on most ARM computers.
pub fn name() -> Option<String> {
    named_in(&fs::read_to_string("/proc/cpuinfo").ok()?)
}

fn named_in(cpuinfo: &str) -> Option<String> {
    cpuinfo
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, value)| key.trim() == "model name" && !value.trim().is_empty())
        .map(|(_, value)| value.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_core_names_it() {
        let text = "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 7 5700X 8-Core Processor\n\nprocessor\t: 1\nmodel name\t: other\n";
        assert_eq!(named_in(text).as_deref(), Some("AMD Ryzen 7 5700X 8-Core Processor"));
        assert_eq!(named_in("processor\t: 0\nCPU implementer\t: 0x41\n"), None);
    }
}
