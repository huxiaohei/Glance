// 后续任务接入前暂时允许
#![allow(dead_code)]

pub mod build;
pub mod mirror;
pub mod model;
pub mod query;
pub mod store;
pub mod text;

#[allow(unused_imports)]
pub use text::{fold, parse, score, Field, Haystack, Terms};
