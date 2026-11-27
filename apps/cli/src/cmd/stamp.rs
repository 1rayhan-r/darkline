use crate::Global;
use crate::out::Fail;
use clap::Args;

#[derive(Args, Debug)]
pub struct StampArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn stamp(_a: &StampArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct NumberArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn number(_a: &NumberArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}
