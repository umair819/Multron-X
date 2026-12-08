export type NavTab =
  | "dashboard"
  | "downloads"
  | "media"
  | "cloud"
  | "torrents"
  | "network"
  | "browser"
  | "settings";

export type AdapterKind = "ethernet" | "wifi" | "usb_tethering" | "virtual" | "other";

export interface NetworkAdapterInfo {
  id: string;
  name: string;
  description: string;
  kind: AdapterKind;
  ip: string;
  gateway: string | null;
  luid: number;
  isIpv4: boolean;
  isLoopback: boolean;
  connected: boolean;
  enabled: boolean;
  linkSpeedBps: number;
  rxBps: number;
  txBps: number;
  totalRxBytes: number;
  totalTxBytes: number;
}

export interface DashboardSummary {
  totalDownloadBps: number;
  totalUploadBps: number;
  activeDownloads: number;
  completedDownloads: number;
  failedDownloads: number;
  activeAdapters: number;
  adapters: NetworkAdapterInfo[];
}

export interface DownloadRecord {
  id: string;
  url: string;
  filename: string;
  savePath: string;
  category: string;
  status: string;
  priority: number;
  totalBytes: number;
  downloadedBytes: number;
  speedBps: number;
  supportsRanges: boolean;
  adaptersUsed: string;
  sha256: string | null;
  error: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface MediaToolsStatus {
  ytdlpInstalled: boolean;
  ytdlpPath: string | null;
  ffmpegInstalled: boolean;
  ffmpegPath: string | null;
}

export interface MediaFormat {
  formatId: string;
  ext: string;
  resolution: string;
  fps: number | null;
  filesize: number | null;
  vcodec: string;
  acodec: string;
  hasVideo: boolean;
  hasAudio: boolean;
  note: string;
}

export interface MediaInfo {
  url: string;
  title: string;
  uploader: string | null;
  durationSeconds: number | null;
  thumbnail: string | null;
  isPlaylist: boolean;
  playlistCount: number;
  formats: MediaFormat[];
  subtitles: string[];
}

export interface MediaDownloadTask {
  id: string;
  url: string;
  title: string;
  formatSpec: string;
  audioOnly: boolean;
  includeSubtitles: boolean;
  status: string;
  percent: number;
  speedText: string;
  etaText: string;
  saveDir: string;
  error: string | null;
}

export interface TorrentSummary {
  id: number;
  infoHash: string;
  name: string;
  state: string;
  progressBytes: number;
  totalBytes: number;
  downloadBps: number;
  uploadBps: number;
  peersConnected: number;
  finished: boolean;
  error: string | null;
  boundInterface: string | null;
}

export interface BrowserBridgeInfo {
  running: boolean;
  port: number;
  authToken: string;
  endpointUrl: string;
  supportedBrowsers: string[];
}

export interface RequestHeaders {
  authorization?: string | null;
  cookie?: string | null;
  referer?: string | null;
  userAgent?: string | null;
}

export interface ResolvedCloudFile {
  directUrl: string;
  filename: string;
  sizeBytes: number;
  supportsRanges: boolean;
  headers: RequestHeaders;
}

export interface CloudResolveResult {
  provider: string;
  originalUrl: string;
  requiresAuth: boolean;
  authHint: string | null;
  files: ResolvedCloudFile[];
}

export interface CloudAccountPublic {
  id: string;
  provider: string;
  label: string;
  authType: string;
  username: string | null;
  secretPreview: string;
  createdAt: number;
}
