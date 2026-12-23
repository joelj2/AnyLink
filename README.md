# AnyLink

A clean, minimal universal media downloader built with **Rust (Axum)** and **React + Tailwind CSS**.

Supports YouTube, Instagram, Facebook, Pinterest, Twitter/X, TikTok, Reddit, and 1,000+ other sites via `yt-dlp` and `gallery-dl`.

## Local Development

```bash
# Prerequisites (macOS)
brew install rust yt-dlp ffmpeg gallery-dl

# 1. Build the frontend bundle (embedded into the Rust binary)
cd frontend && npm install && npm run build && cd ..

# 2. Run the Rust server
cargo run --release
```

Open [http://localhost:3000](http://localhost:3000).

## Free Deploy on Render

1. Push this repository to GitHub.
2. Go to [render.com](https://render.com) → **New +** → **Blueprint** (or **Web Service**).
3. Connect your GitHub repository — Render will automatically detect `render.yaml` and `Dockerfile` on the **Free** plan.
4. Once deployed, Render provides a public `https://<your-app>.onrender.com` URL.
# AnyLink
