//! The commands, by subject.

mod access;
mod ai;
mod basic;
mod community;
mod gaming;
mod news;
mod operate;
pub mod reception;
mod server;
mod tools;
mod voice;

pub use basic::version;

use crate::registry::{Choice, Spec};

pub const ALL: &[&[Spec]] = &[
    basic::COMMANDS,
    access::COMMANDS,
    server::COMMANDS,
    operate::COMMANDS,
    voice::COMMANDS,
    ai::COMMANDS,
    reception::COMMANDS,
    tools::COMMANDS,
    community::COMMANDS,
    gaming::COMMANDS,
    news::COMMANDS,
];

/// Vietnamese and English description of a group of subcommands.
pub fn group(root: &str) -> (&'static str, &'static str) {
    match root {
        "access" => ("Ai được dùng tính năng nào", "Who may use which feature"),
        "bulletin" => ("Tin game cho máy chủ", "Game news for the server"),
        "news" => ("Tin game và gift code", "Game news and gift codes"),
        "giveaway" => ("Giveaway", "Giveaways"),
        "maps" => ("Map của các game", "Maps of games"),
        "match" => ("Tổ chức trận đấu", "Organize matches"),
        "poll" => ("Bình chọn", "Polls"),
        "suggestion" => ("Quản lý góp ý", "Handle suggestions"),
        "vote" => ("Biểu quyết", "Votes"),
        "greeting" => ("Lời chào và tạm biệt", "Welcome and goodbye"),
        "onboarding" => ("Hướng dẫn người mới", "The newcomers' guide"),
        "random" => ("Chọn ngẫu nhiên", "Random choices"),
        "text" => ("Công cụ văn bản", "Text tools"),
        "time" => ("Giờ và múi giờ", "Time and time zones"),
        "conversation" => ("Cách Himeko trò chuyện", "How Himeko talks"),
        "knowledge" => ("Tài liệu của máy chủ", "The server's documents"),
        "prefix" => ("Lệnh của bot khác", "Commands of other bots"),
        "speech" => ("Cách đọc tin nhắn", "How messages are read"),
        "vt" => ("Từ điển viết tắt", "The dictionary"),
        "privacy" => ("Dữ liệu của bạn", "Your data"),
        "server" => ("Các máy chủ có Himeko", "The servers Himeko is in"),
        "settings" => ("Cài đặt của máy chủ", "Settings of this server"),
        _ => ("Nhóm lệnh", "A group of commands"),
    }
}

/// The features, as choices.
pub const FEATURES: &[Choice] = &[
    ("speech", "Đọc tin nhắn", "Speech"),
    ("intelligence", "Trò chuyện AI", "Intelligence"),
    ("assistance", "Trợ giúp và tóm tắt", "Assistance"),
    ("receptionist", "Lễ tân", "Receptionist"),
    ("community", "Cộng đồng", "Community"),
    ("bulletin", "Tin game", "Game bulletin"),
    ("gaming", "Chơi game", "Gaming"),
    ("utilities", "Tiện ích", "Utilities"),
    ("administration", "Quản trị", "Administration"),
];

/// What a command returns, written shorter in the tables.
macro_rules! run {
    ($function:path) => {
        |call| Box::pin($function(call))
    };
}
use run;
