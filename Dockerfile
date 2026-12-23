# Stage 1: Build frontend static assets
FROM node:22-alpine AS frontend
WORKDIR /app/frontend
COPY frontend/package*.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build

# Stage 2: Build Rust binary (with embedded frontend/dist)
FROM rust:bookworm AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock* ./
COPY src ./src
COPY --from=frontend /app/frontend/dist ./frontend/dist
RUN cargo build --release

# Stage 3: Minimal runtime with yt-dlp, gallery-dl, and ffmpeg
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    ffmpeg \
    nodejs \
    python3 \
    python3-pip \
    && pip3 install --no-cache-dir --break-system-packages yt-dlp gallery-dl \
    && apt-get clean \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/anylink /usr/local/bin/anylink

ENV PORT=10000
EXPOSE 10000

CMD ["anylink"]
