use crate::Global;
use crate::out::Fail;
use clap::Args;

#[derive(Args, Debug)]
pub struct DiffArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn run(_a: &DiffArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct TextdiffArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn textdiff(_a: &TextdiffArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DiffDoc {}
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct TextdiffDoc {}
