//! The functions that `packages/bio.mt` declares.

mod analysis;
mod files;
mod glue;
mod seqs;

#[cfg(test)]
mod tests;

use glue::Natives;
use monty_vm::Value;

const fn join<const N: usize>(parts: &[&Natives]) -> [(&'static str, monty_vm::native::NativeFn); N] {
    let mut out: [(&'static str, monty_vm::native::NativeFn); N] = [("", |_, _| Ok(Value::Nil)); N];
    let (mut p, mut n) = (0, 0);
    while p < parts.len() {
        let mut i = 0;
        while i < parts[p].len() {
            out[n] = parts[p][i];
            n += 1;
            i += 1;
        }
        p += 1;
    }
    out
}

const COUNT: usize = seqs::NATIVES.len() + files::NATIVES.len() + analysis::NATIVES.len();
pub static NATIVES: [(&str, monty_vm::native::NativeFn); COUNT] =
    join(&[seqs::NATIVES, files::NATIVES, analysis::NATIVES]);
