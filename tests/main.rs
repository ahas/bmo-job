//! The crate's one test harness (bmo-chat's docs/conventions.md, 「Rust builds」): each file of tests a
//! module of it, sharing the process.

mod guidance;
mod support;

mod access;
mod ask_words;
mod baseline;
mod closes;
mod events;
mod goals;
mod hold_waits;
mod item_changes;
mod item_cli;
mod items;
mod job_ask;
mod job_close;
mod job_close_ahead;
mod job_close_checkouts;
mod keys;
mod label_values;
mod layout;
mod leases;
mod notes;
mod old_token;
mod openapi;
mod operate;
mod platform_mode;
mod plugin;
mod port;
mod questions;
mod reassign;
mod relations;
mod relations_file;
mod reviews;
mod road;
mod run_account;
mod scopes;
mod serve;
mod settle_settings;
mod subscriptions;
mod tags;
mod unanswered;
