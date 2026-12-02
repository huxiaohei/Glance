// 后续任务接入前暂时允许
#![allow(dead_code)]

pub mod build;
pub mod commands;
pub mod dup;
pub mod events;
pub mod mirror;
pub mod model;
pub mod pinyin;
pub mod probe;
pub mod query;
pub mod session;
pub mod smart;
pub mod store;
pub mod text;
pub mod watch;
pub mod worker;

#[allow(unused_imports)]
pub use text::{fold, parse, score, Field, Haystack, Terms};
pub use worker::Handle;
