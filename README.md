# Music-Discord-Bot

A pure Rust Discord music bot using `poise`, `serenity`, `songbird` (with DAVE E2EE), `yt-dlp`, `ffmpeg`, and `deno`.

## Requirements

- [Rust](https://rustup.rs/) (install via `rustup`, then restart your terminal)
- [yt-dlp](https://github.com/yt-dlp/yt-dlp), [FFmpeg](https://ffmpeg.org/), [Deno](https://deno.com/), and [CMake](https://cmake.org/) (needed to compile Opus)
  - **Windows (PowerShell):**
    ```powershell
    winget install yt-dlp.yt-dlp Gyan.FFmpeg DenoLand.Deno Kitware.CMake
    ```
    *(Restart PowerShell after installing so your `PATH` updates.)*
  - **macOS (Homebrew):**
    ```bash
    brew install yt-dlp ffmpeg deno cmake
    ```
  - **Ubuntu / Debian:**
    ```bash
    sudo apt install ffmpeg cmake
    # Install yt-dlp and deno from their official releases
    ```
- A **Discord Bot Token** from the [Discord Developer Portal](https://discord.com/developers/applications)
  - Under **Bot → Privileged Gateway Intents**, enable **Message Content Intent**.

## Setup

1. Clone this repository and enter the folder:
   ```bash
   git clone https://github.com/shimotsukimerin/Music-Discord-Bot
   cd Music-Discord-Bot
   ```
2. Copy the example configuration file:
   ```bash
   # Windows (PowerShell)
   Copy-Item config.example.toml config.toml

   # macOS / Linux
   cp config.example.toml config.toml
   ```
3. Open `config.toml` and paste your Discord bot token:
   ```toml
   [discord]
   token = "YOUR_DISCORD_BOT_TOKEN"
   ```
   *(If `yt-dlp`, `ffmpeg`, or `deno` are not in your `PATH`, you can set their full file paths under `[player]` in `config.toml`.)*

## How to Run

### Quick start (development)
```bash
cargo run
```
> The first build compiles all dependencies including Opus (takes ~1–2 minutes). Subsequent runs start in a few seconds.

### Build a standalone executable (recommended for daily use)
```bash
cargo build --release
```
The compiled binary will be created at:
- **Windows:** `target\release\music-discord-bot.exe`
- **macOS / Linux:** `target/release/music-discord-bot`

Run the binary directly from the project folder (keep `config.toml` next to it).
