// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub use unsat_lib::{audio_pipeline, llm_client, schema, solver};

fn main() {
    unsat_lib::run()
}
