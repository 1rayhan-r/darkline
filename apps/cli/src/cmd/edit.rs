use crate::Global;
use crate::out::Fail;
use clap::Args;

#[derive(Args, Debug)]
pub struct SplitArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn split(_a: &SplitArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct MergeArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn merge(_a: &MergeArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct PagesArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn pages(_a: &PagesArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct RotateArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn rotate(_a: &RotateArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct CropArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn crop(_a: &CropArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct CompressArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn compress(_a: &CompressArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct OptimizeArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn optimize(_a: &OptimizeArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct DecryptArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn decrypt(_a: &DecryptArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct EncryptArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn encrypt(_a: &EncryptArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct MetadataArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn metadata(_a: &MetadataArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(Args, Debug)]
pub struct ImagesToPdfArgs {
    #[arg(num_args = 0..)]
    pub files: Vec<String>,
}

pub fn images_to_pdf(_a: &ImagesToPdfArgs, _g: &Global) -> Result<(), Fail> {
    Err(Fail::unsupported("not implemented yet"))
}

#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct MetadataDoc {}
