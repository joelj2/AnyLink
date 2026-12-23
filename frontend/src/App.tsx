import { useEffect, useState } from 'react'
import {
  ArrowDownToLine,
  Clipboard,
  Film,
  Image as ImageIcon,
  Link2,
  Loader2,
  Music,
  AlertCircle,
  CheckCircle2,
  X,
} from 'lucide-react'

type MediaKind = 'video' | 'audio' | 'image'

interface MediaInfo {
  title: string
  thumbnail: string | null
  duration: number | null
  uploader: string | null
  platform: string
  url: string
  qualities: string[]
  has_video: boolean
  has_image: boolean
}

interface HealthStatus {
  ok: boolean
  yt_dlp: boolean
  ffmpeg: boolean
  gallery_dl: boolean
}

type ProgressEvent =
  | { state: 'queued' }
  | { state: 'downloading'; progress: number; speed?: string; eta?: string }
  | { state: 'processing' }
  | { state: 'ready'; filename: string }
  | { state: 'error'; message: string }

function detectPlatformLabel(url: string): string | null {
  const lower = url.toLowerCase()
  if (!lower.startsWith('http')) return null
  if (lower.includes('youtube.com') || lower.includes('youtu.be')) return 'YouTube'
  if (lower.includes('instagram.com') || lower.includes('instagr.am')) return 'Instagram'
  if (lower.includes('facebook.com') || lower.includes('fb.watch') || lower.includes('fb.com'))
    return 'Facebook'
  if (lower.includes('pinterest.') || lower.includes('pin.it')) return 'Pinterest'
  if (lower.includes('twitter.com') || lower.includes('x.com') || lower.includes('t.co'))
    return 'X / Twitter'
  if (lower.includes('tiktok.com')) return 'TikTok'
  if (lower.includes('reddit.com') || lower.includes('redd.it')) return 'Reddit'
  return 'Web Link'
}

function formatDuration(seconds: number | null): string | null {
  if (!seconds || seconds <= 0) return null
  const mins = Math.floor(seconds / 60)
  const secs = Math.floor(seconds % 60)
  return `${mins}:${secs.toString().padStart(2, '0')}`
}

export default function App() {
  const [url, setUrl] = useState('')
  const [kind, setKind] = useState<MediaKind>('video')
  const [quality, setQuality] = useState('best')
  const [info, setInfo] = useState<MediaInfo | null>(null)
  const [loadingInfo, setLoadingInfo] = useState(false)
  const [downloading, setDownloading] = useState(false)
  const [progress, setProgress] = useState<ProgressEvent | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [health, setHealth] = useState<HealthStatus | null>(null)

  useEffect(() => {
    fetch('/api/health')
      .then((r) => r.json())
      .then(setHealth)
      .catch(() => {})
  }, [])

  const platformLabel = detectPlatformLabel(url)

  async function handlePaste() {
    try {
      const text = await navigator.clipboard.readText()
      if (text) {
        setUrl(text.trim())
        setError(null)
        setInfo(null)
      }
    } catch {
      setError('Clipboard access denied. Paste manually with Cmd/Ctrl+V.')
    }
  }

  async function handleFetchInfo(e?: React.FormEvent) {
    e?.preventDefault()
    if (!url.trim()) return
    setError(null)
    setInfo(null)
    setProgress(null)
    setLoadingInfo(true)

    try {
      const res = await fetch('/api/info', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ url: url.trim() }),
      })
      if (!res.ok) {
        const msg = await res.text()
        throw new Error(msg || 'Failed to inspect link')
      }
      const data: MediaInfo = await res.json()
      setInfo(data)
      if (data.has_image && !data.has_video) {
        setKind('image')
      } else {
        setKind('video')
        setQuality(data.qualities[0] ?? 'best')
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not inspect link')
    } finally {
      setLoadingInfo(false)
    }
  }

  async function handleDownload() {
    if (!url.trim() || downloading) return
    setError(null)
    setDownloading(true)
    setProgress({ state: 'queued' })

    try {
      const res = await fetch('/api/download', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          url: url.trim(),
          kind,
          quality: kind === 'video' ? quality : null,
        }),
      })

      if (!res.ok) {
        const msg = await res.text()
        throw new Error(msg || 'Failed to start download')
      }

      const { job_id } = (await res.json()) as { job_id: string }

      const es = new EventSource(`/api/jobs/${job_id}/events`)
      es.onmessage = (event) => {
        const ev = JSON.parse(event.data) as ProgressEvent
        setProgress(ev)

        if (ev.state === 'ready') {
          es.close()
          setDownloading(false)
          const link = document.createElement('a')
          link.href = `/api/jobs/${job_id}/file`
          link.download = ev.filename
          document.body.appendChild(link)
          link.click()
          link.remove()
        } else if (ev.state === 'error') {
          es.close()
          setDownloading(false)
          setError(ev.message)
        }
      }
      es.onerror = () => {
        es.close()
        setDownloading(false)
      }
    } catch (err) {
      setDownloading(false)
      setProgress(null)
      setError(err instanceof Error ? err.message : 'Download failed')
    }
  }

  const availableQualities = info?.qualities ?? ['best', '1080p', '720p', '480p']

  return (
    <div className="min-h-screen flex flex-col items-center justify-center px-4 py-12">
      <div className="w-full max-w-xl space-y-6">
        {/* Header */}
        <div className="text-center space-y-2">
          <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-zinc-900 border border-zinc-800 text-xs text-zinc-400">
            <Link2 className="w-3.5 h-3.5 text-zinc-300" />
            <span>YouTube · Instagram · Facebook · Pinterest · X</span>
          </div>
          <h1 className="text-3xl font-semibold tracking-tight text-white">AnyLink</h1>
          <p className="text-sm text-zinc-400">
            Paste any media link to download video, audio, or images.
          </p>
        </div>

        {/* Dependency warning if yt-dlp or ffmpeg is missing */}
        {health && !health.ok && (
          <div className="flex items-start gap-2.5 p-3 rounded-xl bg-amber-500/10 border border-amber-500/20 text-amber-200 text-xs">
            <AlertCircle className="w-4 h-4 shrink-0 mt-0.5" />
            <div>
              Missing system tools:{' '}
              {[!health.yt_dlp && 'yt-dlp', !health.ffmpeg && 'ffmpeg']
                .filter(Boolean)
                .join(', ')}
              . Install via <code className="px-1 py-0.5 rounded bg-black/30">brew install yt-dlp ffmpeg gallery-dl</code>.
            </div>
          </div>
        )}

        {/* Main Input Card */}
        <form
          onSubmit={handleFetchInfo}
          className="p-2 rounded-2xl bg-[#141416] border border-zinc-800/80 shadow-2xl space-y-2"
        >
          <div className="flex items-center gap-2">
            <input
              type="url"
              value={url}
              onChange={(e) => {
                setUrl(e.target.value)
                setError(null)
              }}
              placeholder="Paste link here..."
              className="flex-1 bg-transparent px-3 py-2.5 text-sm text-white placeholder:text-zinc-500 focus:outline-none"
            />
            {url ? (
              <button
                type="button"
                onClick={() => {
                  setUrl('')
                  setInfo(null)
                  setError(null)
                  setProgress(null)
                }}
                className="p-2 rounded-xl text-zinc-500 hover:text-zinc-200 hover:bg-zinc-800/60 transition"
                title="Clear"
              >
                <X className="w-4 h-4" />
              </button>
            ) : (
              <button
                type="button"
                onClick={handlePaste}
                className="inline-flex items-center gap-1.5 px-3 py-2 rounded-xl text-xs font-medium text-zinc-300 bg-zinc-800/70 hover:bg-zinc-800 transition"
              >
                <Clipboard className="w-3.5 h-3.5" />
                Paste
              </button>
            )}
            <button
              type="submit"
              disabled={!url.trim() || loadingInfo}
              className="px-4 py-2.5 rounded-xl text-xs font-medium bg-white text-black hover:bg-zinc-200 disabled:opacity-40 disabled:pointer-events-none transition inline-flex items-center gap-1.5"
            >
              {loadingInfo ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : 'Fetch'}
            </button>
          </div>

          {/* Options Bar */}
          <div className="flex flex-wrap items-center justify-between gap-2 px-2 pt-1 pb-1 border-t border-zinc-800/60">
            <div className="flex items-center gap-1">
              {(
                [
                  { id: 'video', label: 'Video', icon: Film },
                  { id: 'audio', label: 'Audio', icon: Music },
                  { id: 'image', label: 'Image', icon: ImageIcon },
                ] as const
              ).map(({ id, label, icon: Icon }) => (
                <button
                  key={id}
                  type="button"
                  onClick={() => setKind(id)}
                  className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs font-medium transition ${
                    kind === id
                      ? 'bg-zinc-800 text-white'
                      : 'text-zinc-400 hover:text-zinc-200'
                  }`}
                >
                  <Icon className="w-3.5 h-3.5" />
                  {label}
                </button>
              ))}
            </div>

            <div className="flex items-center gap-2">
              {platformLabel && (
                <span className="text-[11px] px-2 py-0.5 rounded-md bg-zinc-800/80 text-zinc-300">
                  {platformLabel}
                </span>
              )}
              {kind === 'video' && (
                <select
                  value={quality}
                  onChange={(e) => setQuality(e.target.value)}
                  className="bg-zinc-900 border border-zinc-800 text-xs text-zinc-200 rounded-lg px-2 py-1 focus:outline-none"
                >
                  {availableQualities.map((q) => (
                    <option key={q} value={q}>
                      {q === 'best' ? 'Best Quality' : q}
                    </option>
                  ))}
                </select>
              )}
            </div>
          </div>
        </form>

        {/* Error */}
        {error && (
          <div className="flex items-start gap-2.5 p-3.5 rounded-xl bg-red-500/10 border border-red-500/20 text-red-300 text-xs">
            <AlertCircle className="w-4 h-4 shrink-0 mt-0.5" />
            <span>{error}</span>
          </div>
        )}

        {/* Preview + Download Card */}
        {(info || url.trim()) && (
          <div className="p-4 rounded-2xl bg-[#141416] border border-zinc-800/80 space-y-4">
            {info && (
              <div className="flex gap-3.5 items-center">
                {info.thumbnail && (
                  <img
                    src={info.thumbnail}
                    alt={info.title}
                    className="w-24 h-16 object-cover rounded-lg bg-zinc-900 shrink-0"
                  />
                )}
                <div className="min-w-0 flex-1 space-y-1">
                  <p className="text-sm font-medium text-white truncate">{info.title}</p>
                  <div className="flex items-center gap-2 text-xs text-zinc-400">
                    {info.uploader && <span className="truncate">{info.uploader}</span>}
                    {formatDuration(info.duration) && (
                      <span>· {formatDuration(info.duration)}</span>
                    )}
                  </div>
                </div>
              </div>
            )}

            {/* Progress bar */}
            {progress && progress.state !== 'error' && (
              <div className="space-y-1.5">
                <div className="flex justify-between text-xs text-zinc-400">
                  <span>
                    {progress.state === 'queued' && 'Starting...'}
                    {progress.state === 'downloading' &&
                      `Downloading ${progress.progress.toFixed(1)}%`}
                    {progress.state === 'processing' && 'Merging / converting...'}
                    {progress.state === 'ready' && (
                      <span className="inline-flex items-center gap-1 text-emerald-400">
                        <CheckCircle2 className="w-3.5 h-3.5" />
                        Ready: {progress.filename}
                      </span>
                    )}
                  </span>
                  {progress.state === 'downloading' && progress.speed && (
                    <span>
                      {progress.speed} {progress.eta ? `· ETA ${progress.eta}` : ''}
                    </span>
                  )}
                </div>
                <div className="h-1.5 w-full rounded-full bg-zinc-800 overflow-hidden">
                  <div
                    className="h-full bg-white transition-all duration-200"
                    style={{
                      width: `${
                        progress.state === 'ready'
                          ? 100
                          : progress.state === 'processing'
                            ? 95
                            : progress.state === 'downloading'
                              ? progress.progress
                              : 5
                      }%`,
                    }}
                  />
                </div>
              </div>
            )}

            <button
              type="button"
              onClick={handleDownload}
              disabled={!url.trim() || downloading}
              className="w-full py-2.5 px-4 rounded-xl bg-white text-black text-sm font-medium hover:bg-zinc-200 disabled:opacity-40 disabled:pointer-events-none transition inline-flex items-center justify-center gap-2"
            >
              {downloading ? (
                <>
                  <Loader2 className="w-4 h-4 animate-spin" />
                  Downloading...
                </>
              ) : (
                <>
                  <ArrowDownToLine className="w-4 h-4" />
                  Download {kind === 'audio' ? 'MP3' : kind === 'image' ? 'Image' : quality === 'best' ? 'Best MP4' : `${quality} MP4`}
                </>
              )}
            </button>
          </div>
        )}
      </div>
    </div>
  )
}
