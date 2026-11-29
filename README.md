# LearningTry1 Bot

Bot Telegram yang jalan di Termux untuk ngatur belajar dari GitHub ke Obsidian.

Satu bot untuk 3 kerjaan:
- Fork + Clone repo mentor ke Termux
- Sync catatan ke Obsidian (dan sebaliknya)
- Push + Pull Request ke repo mentor

## Konsep

- **Tanpa Vault Utama.** Tiap materi punya path Vault sendiri-sendiri.
- **Semua perintah harus sebut nama materi.** Bot gak nebak-nebak.
- **Rsync hanya `.md` + gambar.** `.git`, `.obsidian`, file code, `.env` otomatis gak ikut.
- **Navigasi = izin menimpa.**
    - `ke-obsidian` = file di Obsidian boleh ketimpa
    - `dari-obsidian` = file di Termux boleh ketimpa
- **PR selalu dari branch baru.** `belajar/<nama>-YYYYMMDD-HHMMSS`

## Struktur Folder di Termux

```text
~/learningtry1/
  bot                 <- binary hasil build
  bot_config.json     <- config rahasia, JANGAN di-push
  learn/
    web3-course/      <- hasil clone fork kamu
```

## Install di Termux

```bash
pkg update && pkg upgrade
pkg install rust git gh rsync termux-api
termux-setup-storage
```

Login GitHub & Git:

```bash
gh auth login
git config --global user.name "Nama Kamu"
git config --global user.email "email@kamu.com"
```

> Wajib jalanin `termux-setup-storage` dan pencet **Izinkan**. Kalau tidak, folder `~/storage` jadi palsu dan file gak akan muncul di File Manager / Obsidian.

## Build

```bash
cargo build --release
cp target/release/learningtry1-bot ~/learningtry1/bot
chmod +x ~/learningtry1/bot
```

Build pertama agak lama, wajar. Kalau HP kehabisan RAM:

```bash
cargo build --release -j 1
```

## Jalankan Pertama Kali

```bash
~/learningtry1/bot
```

Bot akan nanya 3 hal di terminal (bukan di Telegram):

1. Bot Token dari @BotFather
2. Telegram User ID kamu (cek via @userinfobot) - untuk whitelist
3. GitHub Username kamu

Config tersimpan di `~/learningtry1/bot_config.json`.

Jalankan berikutnya cukup:

```bash
~/learningtry1/bot
```

## Auto-jalan Tiap Buka Termux

Tempel ini ke paling bawah `~/.bashrc`:

```bash
# LearningTry1 Bot
if [ -f "$HOME/learningtry1/bot" ]; then
  read -p "Jalankan LearningTry1 Bot? (y/n) " jawab
  if [ "$jawab" = "y" ] || [ "$jawab" = "Y" ]; then
    "$HOME/learningtry1/bot"
  fi
fi
```

## Cara Pakai di Telegram

Tambah materi baru:

```
/tambah https://github.com/mentor/web3-course
```

Bot akan nanya:

1. Path Vault -> kirim, contoh:

```
~/storage/shared/Documents/Web3
```

2. Nama panggilan -> kirim, contoh:

```
web3-course
```

Bot langsung: Fork -> Clone ke `~/learningtry1/learn/web3-course` -> Rsync pertama ke Vault.

Perintah lain:

```
/list
/sync web3-course ke-obsidian
/sync web3-course dari-obsidian
/push web3-course update chapter 2
/pr web3-course
/pr web3-course Selesai chapter 2
/hapus web3-course
/batal
```

## Aturan Rsync

Yang dijalankan bot:

```bash
rsync -av \
  --include='*/' --include='*.md' \
  --include='assets/**' --include='images/**' --include='img/**' \
  --include='attachments/**' --include='media/**' \
  --include='*.png' --include='*.jpg' --include='*.jpeg' \
  --include='*.gif' --include='*.webp' --include='*.svg' \
  --exclude='*' \
  <source>/ <dest>/
```

Hanya file catatan dan gambar yang pindah.

## Penting: Obsidian

Obsidian hanya menampilkan file yang ada **di dalam folder Vault-nya**.

Jadi pas `/tambah`, path Vault yang kamu kirim harus ada **di dalam** Vault Obsidian kamu.

Contoh, kalau Vault kamu di `Documents/ObsidianVault`, maka kirim:

```
~/storage/shared/Documents/ObsidianVault/Web3
```

Bukan:

```
~/storage/shared/Documents/Web3
```

Kalau salah, file-nya ada di HP tapi gak muncul di Obsidian.

## Keamanan

- `bot_config.json` berisi TOKEN Telegram. Jangan pernah di-push.
- Bot hanya membalas ke `allowed_user_id` yang kamu daftarkan. Orang lain yang chat bot akan ditolak.
- Jika token bocor, revoke di @BotFather, hapus `bot_config.json`, jalankan ulang bot.

## Troubleshooting

| Masalah | Penyebab / Solusi |
| :--- | :--- |
| `Perintah tidak dikenal` pas kirim path | Path diawali `/`. Pakai `~/storage/...` atau update kode ke versi terbaru |
| File gak muncul di File Manager / Obsidian | `~/storage` palsu. Jalankan `rm -rf ~/storage` lalu `termux-setup-storage` dan izinkan |
| File ada di HP tapi gak muncul di Obsidian | Path Vault di luar folder Vault Obsidian. Pakai path di dalam Vault |
| `gh: command not found` | `pkg install gh` lalu `gh auth login` |
| `rsync: command not found` | `pkg install rsync` |
| Bot gak bales | Cek Allowed ID benar, token benar, dan bot masih jalan di Termux |
| PR gagal base `main` | Bot otomatis coba base `master` |

## License

MIT
