use crate::Global;
use crate::out::Fail;
use clap::Args;

#[derive(Args, Debug)]
pub struct RedactArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn run(_a: &RedactArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}
