import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Activity,
  ArrowDownToLine,
  ArrowUpFromLine,
  CheckCircle2,
  CloudDownload,
  Copy,
  Download,
  ExternalLink,
  FolderOpen,
  Globe,
  HardDriveDownload,
  Info,
  KeyRound,
  Layers,
  Magnet,
  Network,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Smartphone,
  Trash2,
  Video,
  Wifi,
  X,
  AlertTriangle,
  Cable,
} from "lucide-react";
import {
  BrowserBridgeInfo,
  CloudAccountPublic,
  CloudResolveResult,
  DashboardSummary,
  DownloadRecord,
  MediaDownloadTask,
  MediaInfo,
  MediaToolsStatus,
  NavTab,
  NetworkAdapterInfo,
  ResolvedCloudFile,
  TorrentSummary,
} from "./types";
import { formatBytes, formatEta, formatSpeedBps } from "./format";

function Sparkline({ values, color = "#38bdf8" }: { values: number[]; color?: string }) {
  const max = Math.max(1, ...values);
  const pts = values
    .map((v, i) => {
      const x = (i / Math.max(1, values.length - 1)) * 100;
      const y = 100 - (v / max) * 85 - 5;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  return (
    <svg viewBox="0 0 100 100" preserveAspectRatio="none" className="w-full h-12 overflow-visible">
      <polyline
        fill="none"
        stroke={color}
        strokeWidth="2.5"
        strokeLinecap="round"
        strokeLinejoin="round"
        points={pts}
      />
    </svg>
  );
}

export default function App() {
  const [tab, setTab] = useState<NavTab>("dashboard");
  const [summary, setSummary] = useState<DashboardSummary | null>(null);
  const [downloads, setDownloads] = useState<DownloadRecord[]>([]);
  const [speedHistory, setSpeedHistory] = useState<number[]>(Array(24).fill(0));
  const [adapterHistory, setAdapterHistory] = useState<Record<string, number[]>>({});
  const [etaMap, setEtaMap] = useState<Record<string, number | null>>({});

  // Downloads UI state
  const [newUrl, setNewUrl] = useState("");
  const [newFilename, setNewFilename] = useState("");
  const [newPriority, setNewPriority] = useState(2);
  const [searchQuery, setSearchQuery] = useState("");
  const [statusFilter, setStatusFilter] = useState("all");
  const [dlError, setDlError] = useState<string | null>(null);
  const [addingDl, setAddingDl] = useState(false);
  const [selectedDownloadId, setSelectedDownloadId] = useState<string | null>(null);
  const [copiedDetailUrl, setCopiedDetailUrl] = useState(false);
  const [detailActionError, setDetailActionError] = useState<string | null>(null);
  const selectedDownload = useMemo(
    () => downloads.find((d) => d.id === selectedDownloadId) ?? null,
    [downloads, selectedDownloadId]
  );

  // Media UI state
  const [mediaTools, setMediaTools] = useState<MediaToolsStatus | null>(null);
  const [installingYtdlp, setInstallingYtdlp] = useState(false);
  const [mediaUrl, setMediaUrl] = useState("");
  const [mediaInfo, setMediaInfo] = useState<MediaInfo | null>(null);
  const [extractingMedia, setExtractingMedia] = useState(false);
  const [mediaError, setMediaError] = useState<string | null>(null);
  const [selectedFormat, setSelectedFormat] = useState("bv*+ba/b");
  const [audioOnly, setAudioOnly] = useState(false);
  const [includeSubs, setIncludeSubs] = useState(false);
  const [mediaTasks, setMediaTasks] = useState<MediaDownloadTask[]>([]);

  // Cloud / File Transfer UI state
  const [cloudUrl, setCloudUrl] = useState("");
  const [cloudAccountId, setCloudAccountId] = useState("");
  const [cloudResult, setCloudResult] = useState<CloudResolveResult | null>(null);
  const [resolvingCloud, setResolvingCloud] = useState(false);
  const [cloudError, setCloudError] = useState<string | null>(null);
  const [cloudAccounts, setCloudAccounts] = useState<CloudAccountPublic[]>([]);
  const [accProvider, setAccProvider] = useState("google_drive");
  const [accLabel, setAccLabel] = useState("");
  const [accAuthType, setAccAuthType] = useState("oauth_token");
  const [accUsername, setAccUsername] = useState("");
  const [accSecret, setAccSecret] = useState("");
  const [accMsg, setAccMsg] = useState<string | null>(null);

  // Torrent UI state
  const [torrentInput, setTorrentInput] = useState("");
  const [torrentSeq, setTorrentSeq] = useState(false);
  const [torrents, setTorrents] = useState<TorrentSummary[]>([]);
  const [torrentErr, setTorrentErr] = useState<string | null>(null);
  const [torrentIface, setTorrentIface] = useState("");

  // Network / Settings / Browser state
  const [autoSelect, setAutoSelect] = useState(true);
  const [bridge, setBridge] = useState<BrowserBridgeInfo | null>(null);
  const [downloadDir, setDownloadDir] = useState("");
  const [connsPerAdapter, setConnsPerAdapter] = useState(2);
  const [copiedToken, setCopiedToken] = useState(false);

  async function refreshAll() {
    try {
      const [sum, dls, mt, mTasks, tors, br, dir, cAccs] = await Promise.all([
        invoke<DashboardSummary>("get_dashboard_summary"),
        invoke<DownloadRecord[]>("list_downloads"),
        invoke<MediaToolsStatus>("media_tools_status"),
        invoke<MediaDownloadTask[]>("list_media_tasks"),
        invoke<TorrentSummary[]>("list_torrents").catch(() => []),
        invoke<BrowserBridgeInfo>("get_browser_bridge_info"),
        invoke<string>("get_download_dir"),
        invoke<CloudAccountPublic[]>("list_cloud_accounts").catch(() => []),
      ]);
      setSummary(sum);
      setDownloads(dls);
      setMediaTools(mt);
      setMediaTasks(mTasks);
      setTorrents(tors);
      setBridge(br);
      setDownloadDir(dir);
      setCloudAccounts(cAccs);
      setSpeedHistory((prev) => [...prev.slice(1), sum.totalDownloadBps]);
      setAdapterHistory((prev) => {
        const next: Record<string, number[]> = { ...prev };
        for (const a of sum.adapters) {
          const hist = next[a.id] ?? Array(20).fill(0);
          next[a.id] = [...hist.slice(1), a.rxBps];
        }
        return next;
      });
    } catch (e) {
      console.error(e);
    }
  }

  useEffect(() => {
    refreshAll();
    const timer = setInterval(refreshAll, 1200);
    const unlistenPromise = listen<{
      id: string;
      downloadedBytes: number;
      totalBytes: number;
      speedBps: number;
      etaSeconds: number | null;
      adaptersUsed: string[];
      status: string;
      error: string | null;
    }>("download-progress", (event) => {
      const p = event.payload;
      setEtaMap((prev) => ({ ...prev, [p.id]: p.etaSeconds }));
      setDownloads((prev) =>
        prev.map((d) =>
          d.id === p.id
            ? {
                ...d,
                downloadedBytes: p.downloadedBytes,
                totalBytes: p.totalBytes || d.totalBytes,
                speedBps: p.speedBps,
                status: p.status,
                error: p.error,
                adaptersUsed: JSON.stringify(p.adaptersUsed),
              }
            : d
        )
      );
    });
    return () => {
      clearInterval(timer);
      unlistenPromise.then((u) => u());
    };
  }, []);

  async function handleAddDownload(e: React.FormEvent) {
    e.preventDefault();
    const trimmed = newUrl.trim();
    if (!trimmed) return;

    // Auto-route cloud / file-transfer URLs (Google Drive, Takeout, WeTransfer, SendGB, Dropbox, MediaFire, GoFile, Pixeldrain, OneDrive)
    if (/^https?:\/\/([^/]*usercontent\.google\.com|drive\.google\.com|docs\.google\.com|wetransfer\.com|we\.tl|sendgb\.com|www\.sendgb\.com|www\.dropbox\.com|dropbox\.com|www\.mediafire\.com|mediafire\.com|gofile\.io|pixeldrain\.com|1drv\.ms|onedrive\.live\.com)\//i.test(trimmed)) {
      setTab("cloud");
      setCloudUrl(trimmed);
      setNewUrl("");
      await resolveCloudLink(trimmed, cloudAccountId);
      return;
    }

    // Auto-route video/social URLs to Video Downloader instead of downloading raw HTML
    if (/^https?:\/\/(www\.|m\.)?(youtube\.com|youtu\.be|tiktok\.com|instagram\.com|facebook\.com|fb\.watch|x\.com|twitter\.com|vimeo\.com|dailymotion\.com|reddit\.com)\//i.test(trimmed)) {
      setTab("media");
      setMediaUrl(trimmed);
      setNewUrl("");
      setMediaError(null);
      setExtractingMedia(true);
      try {
        const info = await invoke<MediaInfo>("extract_media_info", { url: trimmed });
        setMediaInfo(info);
      } catch (err) {
        setMediaError(String(err));
      } finally {
        setExtractingMedia(false);
      }
      return;
    }

    setDlError(null);
    setAddingDl(true);
    try {
      await invoke("enqueue_download", {
        url: trimmed,
        filename: newFilename.trim() || null,
        priority: newPriority,
      });
      setNewUrl("");
      setNewFilename("");
      await refreshAll();
    } catch (err) {
      setDlError(String(err));
    } finally {
      setAddingDl(false);
    }
  }

  async function handleToggleAdapter(a: NetworkAdapterInfo) {
    await invoke("set_adapter_enabled", { id: a.id, enabled: !a.enabled });
    await refreshAll();
  }

  async function handleExtractMedia(e: React.FormEvent) {
    e.preventDefault();
    if (!mediaUrl.trim()) return;
    setMediaError(null);
    setExtractingMedia(true);
    try {
      const info = await invoke<MediaInfo>("extract_media_info", { url: mediaUrl.trim() });
      setMediaInfo(info);
    } catch (err) {
      setMediaError(String(err));
    } finally {
      setExtractingMedia(false);
    }
  }

  async function handleStartMediaDownload() {
    if (!mediaInfo) return;
    setMediaError(null);
    try {
      await invoke("start_media_download", {
        url: mediaInfo.url,
        title: mediaInfo.title,
        formatSpec: selectedFormat,
        audioOnly,
        includeSubtitles: includeSubs,
      });
      await refreshAll();
    } catch (err) {
      setMediaError(String(err));
    }
  }

  async function resolveCloudLink(urlStr: string, accId: string) {
    setCloudError(null);
    setCloudResult(null);
    setResolvingCloud(true);
    try {
      const res = await invoke<CloudResolveResult>("resolve_cloud_transfer", {
        url: urlStr,
        accountId: accId || null,
      });
      setCloudResult(res);
    } catch (err) {
      setCloudError(String(err));
    } finally {
      setResolvingCloud(false);
    }
  }

  async function handleResolveCloud(e: React.FormEvent) {
    e.preventDefault();
    if (!cloudUrl.trim()) return;
    await resolveCloudLink(cloudUrl.trim(), cloudAccountId);
  }

  async function handleStartCloudFile(f: ResolvedCloudFile, provider: string) {
    setCloudError(null);
    try {
      await invoke("start_cloud_download", {
        directUrl: f.directUrl,
        filename: f.filename,
        headers: f.headers,
        provider,
      });
      setTab("downloads");
      await refreshAll();
    } catch (err) {
      setCloudError(String(err));
    }
  }

  async function handleSaveCloudAccount(e: React.FormEvent) {
    e.preventDefault();
    setAccMsg(null);
    try {
      const updated = await invoke<CloudAccountPublic[]>("save_cloud_account", {
        provider: accProvider,
        label: accLabel,
        authType: accAuthType,
        username: accUsername || null,
        secret: accSecret,
      });
      setCloudAccounts(updated);
      setAccLabel("");
      setAccUsername("");
      setAccSecret("");
      setAccMsg("Account saved locally in encrypted SQLite storage.");
    } catch (err) {
      setAccMsg("Error: " + String(err));
    }
  }

  async function handleAddTorrent(e: React.FormEvent) {
    e.preventDefault();
    if (!torrentInput.trim()) return;
    setTorrentErr(null);
    try {
      await invoke("add_torrent", { source: torrentInput.trim(), sequential: torrentSeq });
      setTorrentInput("");
      await refreshAll();
    } catch (err) {
      setTorrentErr(String(err));
    }
  }

  async function handleBrowseFolder() {
    const selected = await openDialog({ directory: true, multiple: false });
    if (typeof selected === "string" && selected) {
      await invoke("set_download_dir", { path: selected });
      setDownloadDir(selected);
    }
  }

  const filteredDownloads = useMemo(() => {
    return downloads.filter((d) => {
      if (statusFilter !== "all" && d.status !== statusFilter) return false;
      if (
        searchQuery.trim() &&
        !d.filename.toLowerCase().includes(searchQuery.toLowerCase()) &&
        !d.url.toLowerCase().includes(searchQuery.toLowerCase())
      ) {
        return false;
      }
      return true;
    });
  }, [downloads, statusFilter, searchQuery]);

  const navItems: { id: NavTab; label: string; icon: React.ReactNode }[] = [
    { id: "dashboard", label: "Dashboard", icon: <Activity className="w-4 h-4" /> },
    { id: "downloads", label: "Downloads", icon: <Download className="w-4 h-4" /> },
    { id: "media", label: "Video Downloader", icon: <Video className="w-4 h-4" /> },
    { id: "cloud", label: "File Transfers", icon: <CloudDownload className="w-4 h-4" /> },
    { id: "torrents", label: "Torrent Manager", icon: <Magnet className="w-4 h-4" /> },
    { id: "network", label: "Network Manager", icon: <Network className="w-4 h-4" /> },
    { id: "browser", label: "Browser Integration", icon: <Globe className="w-4 h-4" /> },
    { id: "settings", label: "Settings", icon: <Settings className="w-4 h-4" /> },
  ];

  function adapterIcon(kind: NetworkAdapterInfo["kind"]) {
    switch (kind) {
      case "ethernet":
        return <Cable className="w-4 h-4 text-sky-400" />;
      case "wifi":
        return <Wifi className="w-4 h-4 text-emerald-400" />;
      case "usb_tethering":
        return <Smartphone className="w-4 h-4 text-amber-400" />;
      default:
        return <Layers className="w-4 h-4 text-slate-400" />;
    }
  }

  return (
    <div className="flex h-screen w-screen overflow-hidden text-slate-100">
      {/* Sidebar */}
      <aside className="w-64 shrink-0 border-r border-slate-800/80 bg-[#080d17]/90 backdrop-blur-xl flex flex-col justify-between p-4">
        <div>
          <div className="flex items-center gap-3 px-2 py-3 mb-4">
            <div className="w-10 h-10 rounded-xl bg-gradient-to-br from-sky-500 to-cyan-400 flex items-center justify-center shadow-lg shadow-sky-500/20">
              <HardDriveDownload className="w-5 h-5 text-slate-950" />
            </div>
            <div>
              <h1 className="font-bold text-base tracking-tight text-white">MULTRON X</h1>
              <p className="text-[11px] text-sky-400 font-medium">Multi-Internet Engine</p>
            </div>
          </div>

          <nav className="space-y-1">
            {navItems.map((item) => (
              <button
                key={item.id}
                onClick={() => setTab(item.id)}
                className={`w-full flex items-center gap-3 px-3.5 py-2.5 rounded-xl text-sm font-medium transition cursor-pointer ${
                  tab === item.id
                    ? "bg-sky-500/15 text-sky-300 border border-sky-500/30 shadow-sm"
                    : "text-slate-400 hover:text-slate-200 hover:bg-slate-800/50 border border-transparent"
                }`}
              >
                {item.icon}
                <span>{item.label}</span>
              </button>
            ))}
          </nav>
        </div>

        <div className="space-y-3">
          <div className="glass-card rounded-2xl p-3.5 space-y-2 text-xs">
            <div className="flex items-center justify-between text-slate-400">
              <span>Active Adapters</span>
              <span className="font-bold text-emerald-400">{summary?.activeAdapters ?? 0}</span>
            </div>
            <div className="flex items-center justify-between text-slate-400">
              <span>Live Down</span>
              <span className="font-mono font-semibold text-sky-300">
                {formatSpeedBps(summary?.totalDownloadBps ?? 0)}
              </span>
            </div>
            <div className="flex items-center justify-between text-slate-400">
              <span>Live Up</span>
              <span className="font-mono font-semibold text-violet-300">
                {formatSpeedBps(summary?.totalUploadBps ?? 0)}
              </span>
            </div>
          </div>
          <div className="text-center text-[11px] text-slate-500 font-medium">
            Powered by{" "}
            <a
              href="https://tech-brain.duckdns.org/"
              onClick={(e) => {
                e.preventDefault();
                openUrl("https://tech-brain.duckdns.org/");
              }}
              className="text-sky-400 hover:text-sky-300 hover:underline font-semibold cursor-pointer"
              title="https://tech-brain.duckdns.org/"
            >
              TechBrain
            </a>
          </div>
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 overflow-y-auto p-6 space-y-6">
        {tab === "dashboard" && (
          <div className="space-y-6">
            <div className="flex items-center justify-between">
              <div>
                <h2 className="text-2xl font-bold text-white">Dashboard</h2>
                <p className="text-xs text-slate-400 mt-0.5">
                  Real-time OS adapter throughput & unified download activity
                </p>
              </div>
              <button
                onClick={() => setTab("downloads")}
                className="bg-sky-500 hover:bg-sky-400 text-slate-950 font-semibold text-xs px-4 py-2 rounded-xl transition flex items-center gap-1.5 cursor-pointer"
              >
                <Plus className="w-4 h-4" /> New Download
              </button>
            </div>

            <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
              <div className="glass-card rounded-2xl p-4">
                <div className="flex items-center justify-between text-xs text-slate-400 mb-2">
                  <span>Download Speed</span>
                  <ArrowDownToLine className="w-4 h-4 text-sky-400" />
                </div>
                <div className="text-2xl font-bold text-white font-mono">
                  {formatSpeedBps(summary?.totalDownloadBps ?? 0)}
                </div>
              </div>
              <div className="glass-card rounded-2xl p-4">
                <div className="flex items-center justify-between text-xs text-slate-400 mb-2">
                  <span>Upload Speed</span>
                  <ArrowUpFromLine className="w-4 h-4 text-violet-400" />
                </div>
                <div className="text-2xl font-bold text-white font-mono">
                  {formatSpeedBps(summary?.totalUploadBps ?? 0)}
                </div>
              </div>
              <div className="glass-card rounded-2xl p-4">
                <div className="flex items-center justify-between text-xs text-slate-400 mb-2">
                  <span>Downloads</span>
                  <Download className="w-4 h-4 text-emerald-400" />
                </div>
                <div className="text-sm font-semibold text-slate-200 space-y-0.5">
                  <div>Active: <span className="text-sky-400">{summary?.activeDownloads ?? 0}</span></div>
                  <div>Done: <span className="text-emerald-400">{summary?.completedDownloads ?? 0}</span> · Failed: <span className="text-rose-400">{summary?.failedDownloads ?? 0}</span></div>
                </div>
              </div>
              <div className="glass-card rounded-2xl p-4">
                <div className="flex items-center justify-between text-xs text-slate-400 mb-2">
                  <span>Active Interfaces</span>
                  <Network className="w-4 h-4 text-amber-400" />
                </div>
                <div className="text-2xl font-bold text-white">
                  {summary?.activeAdapters ?? 0}
                  <span className="text-xs font-normal text-slate-400 ml-2">ready</span>
                </div>
              </div>
            </div>

            <div className="glass-card rounded-2xl p-5">
              <div className="flex items-center justify-between mb-3">
                <h3 className="text-sm font-semibold text-slate-200">Overall Download Utilization</h3>
                <span className="text-xs text-slate-400 font-mono">
                  Peak: {formatSpeedBps(Math.max(0, ...speedHistory))}
                </span>
              </div>
              <Sparkline values={speedHistory} color="#38bdf8" />
            </div>

            <div>
              <h3 className="text-sm font-semibold text-slate-300 mb-3">Network Interfaces</h3>
              <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
                {(summary?.adapters ?? []).filter((a) => a.isIpv4 && !a.isLoopback).map((a) => (
                  <div key={a.id} className="glass-card rounded-2xl p-4 flex flex-col justify-between gap-2">
                    <div className="flex items-start justify-between gap-2">
                      <div className="flex items-center gap-2.5 min-w-0">
                        {adapterIcon(a.kind)}
                        <div className="min-w-0">
                          <div className="font-semibold text-sm text-white truncate">{a.name}</div>
                          <div className="text-[11px] text-slate-400 truncate">{a.ip}</div>
                        </div>
                      </div>
                      <span
                        className={`text-[10px] font-bold px-2 py-0.5 rounded-full ${
                          a.enabled
                            ? "bg-emerald-500/15 text-emerald-300 border border-emerald-500/30"
                            : "bg-slate-800 text-slate-400"
                        }`}
                      >
                        {a.enabled ? "Enabled" : "Disabled"}
                      </span>
                    </div>
                    <div className="flex items-center justify-between text-xs font-mono text-slate-300 pt-1">
                      <span>↓ {formatSpeedBps(a.rxBps)}</span>
                      <span>↑ {formatSpeedBps(a.txBps)}</span>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          </div>
        )}

        {tab === "downloads" && (
          <div className="space-y-5">
            <h2 className="text-2xl font-bold text-white">Download Manager</h2>

            <form onSubmit={handleAddDownload} className="glass-card rounded-2xl p-4 space-y-3">
              <div className="flex flex-col md:flex-row gap-3">
                <input
                  type="url"
                  required
                  value={newUrl}
                  onChange={(e) => setNewUrl(e.target.value)}
                  placeholder="Paste HTTP / HTTPS download URL..."
                  className="flex-1 bg-slate-900/80 border border-slate-700/80 rounded-xl px-4 py-2.5 text-sm text-white outline-none focus:border-sky-500"
                />
                <input
                  type="text"
                  value={newFilename}
                  onChange={(e) => setNewFilename(e.target.value)}
                  placeholder="Filename (optional)"
                  className="w-full md:w-52 bg-slate-900/80 border border-slate-700/80 rounded-xl px-3.5 py-2.5 text-sm text-white outline-none focus:border-sky-500"
                />
                <select
                  value={newPriority}
                  onChange={(e) => setNewPriority(Number(e.target.value))}
                  className="bg-slate-900/80 border border-slate-700/80 rounded-xl px-3 py-2.5 text-sm text-white outline-none"
                >
                  <option value={3}>High Priority</option>
                  <option value={2}>Normal</option>
                  <option value={1}>Low</option>
                </select>
                <button
                  disabled={addingDl}
                  type="submit"
                  className="bg-sky-500 hover:bg-sky-400 disabled:opacity-50 text-slate-950 font-bold px-5 py-2.5 rounded-xl text-sm transition cursor-pointer"
                >
                  {addingDl ? "Probing..." : "Download"}
                </button>
              </div>
              {dlError && <p className="text-xs text-rose-400">{dlError}</p>}
            </form>

            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-2 bg-slate-900/70 border border-slate-800 rounded-xl px-3 py-2 w-72">
                <Search className="w-4 h-4 text-slate-400" />
                <input
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="Search downloads..."
                  className="bg-transparent text-xs text-white outline-none w-full"
                />
              </div>
              <div className="flex gap-1.5 text-xs">
                {["all", "downloading", "paused", "completed", "failed"].map((st) => (
                  <button
                    key={st}
                    onClick={() => setStatusFilter(st)}
                    className={`px-3 py-1.5 rounded-xl capitalize font-medium cursor-pointer transition ${
                      statusFilter === st
                        ? "bg-sky-500/20 text-sky-300 border border-sky-500/30"
                        : "bg-slate-900/60 text-slate-400 hover:text-white"
                    }`}
                  >
                    {st}
                  </button>
                ))}
              </div>
            </div>

            <div className="space-y-3">
              {filteredDownloads.length === 0 && (
                <div className="glass-card rounded-2xl p-10 text-center text-slate-400 text-sm">
                  No downloads match your filter.
                </div>
              )}
              {filteredDownloads.map((d) => {
                const pct = d.totalBytes > 0 ? Math.min(100, (d.downloadedBytes / d.totalBytes) * 100) : 0;
                const adaptersList: string[] = (() => {
                  try {
                    return JSON.parse(d.adaptersUsed || "[]");
                  } catch {
                    return [];
                  }
                })();
                return (
                  <div
                    key={d.id}
                    onClick={() => {
                      setDetailActionError(null);
                      setSelectedDownloadId(d.id);
                    }}
                    className={`glass-card rounded-2xl p-4 space-y-2.5 cursor-pointer transition hover:border-sky-500/40 ${
                      selectedDownloadId === d.id ? "border-sky-400/60 ring-1 ring-sky-400/30" : ""
                    }`}
                  >
                    <div className="flex items-start justify-between gap-4">
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="font-semibold text-sm text-white truncate">{d.filename}</span>
                          <span className="text-[10px] uppercase tracking-wider px-2 py-0.5 rounded-md bg-slate-800 text-slate-300 shrink-0">
                            {d.category}
                          </span>
                        </div>
                        <div className="text-[11px] text-slate-400 truncate">{d.savePath}</div>
                      </div>
                      <div className="flex items-center gap-1.5 shrink-0">
                        {d.status === "completed" && d.savePath && (
                          <button
                            onClick={(e) => {
                              e.stopPropagation();
                              invoke("open_downloaded_file", { path: d.savePath }).catch((err) =>
                                setDlError(String(err))
                              );
                            }}
                            className="p-2 rounded-lg bg-slate-800 hover:bg-emerald-950/70 text-emerald-300 cursor-pointer"
                            title="Open File"
                          >
                            <ExternalLink className="w-4 h-4" />
                          </button>
                        )}
                        {d.savePath && (
                          <button
                            onClick={(e) => {
                              e.stopPropagation();
                              invoke("open_path_in_explorer", { path: d.savePath, selectFile: true }).catch(
                                (err) => setDlError(String(err))
                              );
                            }}
                            className="p-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-sky-300 cursor-pointer"
                            title="Open Folder"
                          >
                            <FolderOpen className="w-4 h-4" />
                          </button>
                        )}
                        {d.status === "downloading" ? (
                          <button
                            onClick={(e) => {
                              e.stopPropagation();
                              invoke("pause_download", { id: d.id }).then(refreshAll);
                            }}
                            className="p-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-amber-300 cursor-pointer"
                            title="Pause"
                          >
                            <Pause className="w-4 h-4" />
                          </button>
                        ) : d.status !== "completed" ? (
                          <button
                            onClick={(e) => {
                              e.stopPropagation();
                              if (d.category === "media") {
                                setMediaUrl(d.url);
                                setTab("media");
                              } else {
                                invoke("resume_download", { id: d.id }).then(refreshAll);
                              }
                            }}
                            className="p-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-emerald-300 cursor-pointer"
                            title={d.category === "media" ? "Re-open in Video Downloader" : "Resume / Retry"}
                          >
                            <Play className="w-4 h-4" />
                          </button>
                        ) : null}
                        <button
                          onClick={(e) => {
                            e.stopPropagation();
                            setDetailActionError(null);
                            setSelectedDownloadId(d.id);
                          }}
                          className="p-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 cursor-pointer"
                          title="Download Details"
                        >
                          <Info className="w-4 h-4" />
                        </button>
                        <button
                          onClick={(e) => {
                            e.stopPropagation();
                            if (selectedDownloadId === d.id) setSelectedDownloadId(null);
                            invoke("delete_download", { id: d.id }).then(refreshAll);
                          }}
                          className="p-2 rounded-lg bg-slate-800 hover:bg-rose-950/80 text-rose-400 cursor-pointer"
                          title="Delete"
                        >
                          <Trash2 className="w-4 h-4" />
                        </button>
                      </div>
                    </div>

                    <div className="w-full bg-slate-800/80 h-2 rounded-full overflow-hidden">
                      <div
                        className={`h-full transition-all duration-300 ${
                          d.status === "completed"
                            ? "bg-emerald-400"
                            : d.status === "failed"
                            ? "bg-rose-500"
                            : "bg-sky-400"
                        }`}
                        style={{ width: `${d.status === "completed" ? 100 : pct}%` }}
                      />
                    </div>

                    <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-slate-400">
                      <span className="font-mono">
                        {formatBytes(d.downloadedBytes)} / {d.totalBytes > 0 ? formatBytes(d.totalBytes) : "?"} ({pct.toFixed(1)}%)
                      </span>
                      <div className="flex items-center gap-3">
                        <span className="capitalize font-semibold text-slate-200">{d.status}</span>
                        {d.status === "downloading" && (
                          <>
                            <span className="font-mono text-sky-300">{formatSpeedBps(d.speedBps)}</span>
                            <span>ETA: {formatEta(etaMap[d.id])}</span>
                          </>
                        )}
                        {adaptersList.length > 0 && (
                          <span className="text-[11px] bg-slate-800/90 px-2 py-0.5 rounded-md text-sky-300">
                            {adaptersList.join(" + ")}
                          </span>
                        )}
                      </div>
                    </div>
                    {d.error && <div className="text-xs text-rose-400">{d.error}</div>}
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {tab === "media" && (
          <div className="space-y-5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <h2 className="text-2xl font-bold text-white">Video & Social Media Downloader</h2>
                <p className="text-xs text-slate-400">
                  Supports YouTube, Facebook, Instagram, TikTok, X, Reddit, Vimeo, Dailymotion via yt-dlp
                </p>
              </div>
              {!mediaTools?.ytdlpInstalled ? (
                <button
                  disabled={installingYtdlp}
                  onClick={async () => {
                    setInstallingYtdlp(true);
                    setMediaError(null);
                    try {
                      await invoke("install_ytdlp");
                      await refreshAll();
                    } catch (e) {
                      setMediaError(String(e));
                    } finally {
                      setInstallingYtdlp(false);
                    }
                  }}
                  className="bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-xs px-4 py-2 rounded-xl cursor-pointer"
                >
                  {installingYtdlp ? "Downloading yt-dlp..." : "Install yt-dlp Backend"}
                </button>
              ) : (
                <span className="inline-flex items-center gap-1.5 text-xs bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 px-3 py-1.5 rounded-xl">
                  <CheckCircle2 className="w-4 h-4" /> yt-dlp Ready
                </span>
              )}
            </div>

            <form onSubmit={handleExtractMedia} className="glass-card rounded-2xl p-4 flex gap-3">
              <input
                type="url"
                required
                value={mediaUrl}
                onChange={(e) => setMediaUrl(e.target.value)}
                placeholder="Paste YouTube, TikTok, Instagram, Facebook, or X link..."
                className="flex-1 bg-slate-900/80 border border-slate-700/80 rounded-xl px-4 py-2.5 text-sm text-white outline-none focus:border-sky-500"
              />
              <button
                disabled={extractingMedia}
                type="submit"
                className="bg-sky-500 hover:bg-sky-400 disabled:opacity-50 text-slate-950 font-bold px-5 py-2.5 rounded-xl text-sm cursor-pointer"
              >
                {extractingMedia ? "Fetching..." : "Inspect Media"}
              </button>
            </form>
            {mediaError && <div className="text-xs text-rose-400">{mediaError}</div>}

            {mediaInfo && (
              <div className="glass-card rounded-2xl p-5 flex flex-col md:flex-row gap-5">
                {mediaInfo.thumbnail && (
                  <img
                    src={mediaInfo.thumbnail}
                    alt={mediaInfo.title}
                    className="w-60 h-36 object-cover rounded-xl border border-slate-800 shrink-0"
                  />
                )}
                <div className="flex-1 space-y-3">
                  <div>
                    <h3 className="font-bold text-base text-white">{mediaInfo.title}</h3>
                    <p className="text-xs text-slate-400">
                      {mediaInfo.uploader || "Unknown Creator"}
                      {mediaInfo.isPlaylist ? ` · Playlist (${mediaInfo.playlistCount} items)` : ""}
                    </p>
                  </div>
                  <div className="flex flex-wrap gap-3 items-center">
                    <select
                      disabled={audioOnly}
                      value={selectedFormat}
                      onChange={(e) => setSelectedFormat(e.target.value)}
                      className="bg-slate-900 border border-slate-700 rounded-xl px-3 py-2 text-xs text-white max-w-xs"
                    >
                      <option value="bv*+ba/b">Best Quality (Auto Merge)</option>
                      <option value="best[height<=1080]">Up to 1080p</option>
                      <option value="best[height<=720]">Up to 720p</option>
                      {mediaInfo.formats.slice(0, 20).map((f) => (
                        <option key={f.formatId} value={f.formatId}>
                          {f.resolution} · {f.ext} {f.filesize ? `(${formatBytes(f.filesize)})` : ""}
                        </option>
                      ))}
                    </select>
                    <label className="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
                      <input type="checkbox" checked={audioOnly} onChange={(e) => setAudioOnly(e.target.checked)} />
                      Audio Only (MP3)
                    </label>
                    <label className="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
                      <input type="checkbox" checked={includeSubs} onChange={(e) => setIncludeSubs(e.target.checked)} />
                      Subtitles
                    </label>
                    <button
                      onClick={handleStartMediaDownload}
                      className="bg-emerald-500 hover:bg-emerald-400 text-slate-950 font-bold text-xs px-4 py-2 rounded-xl cursor-pointer"
                    >
                      Start Download
                    </button>
                  </div>
                </div>
              </div>
            )}

            <div className="space-y-2.5">
              {mediaTasks.map((t) => (
                <div key={t.id} className="glass-card rounded-2xl p-4 space-y-2">
                  <div className="flex items-center justify-between text-sm">
                    <span className="font-semibold text-white truncate">{t.title}</span>
                    <span className="text-xs font-mono text-sky-300">
                      {t.percent.toFixed(1)}% {t.speedText} {t.etaText ? `· ETA ${t.etaText}` : ""}
                    </span>
                  </div>
                  <div className="w-full bg-slate-800 h-2 rounded-full overflow-hidden">
                    <div className="h-full bg-emerald-400 transition-all" style={{ width: `${t.percent}%` }} />
                  </div>
                  <div className="flex justify-between items-center text-xs text-slate-400">
                    <span className="capitalize">{t.status}</span>
                    <div className="flex items-center gap-3">
                      {t.saveDir && (
                        <button
                          onClick={() =>
                            invoke("open_path_in_explorer", { path: t.saveDir, selectFile: false }).catch(
                              (err) => setMediaError(String(err))
                            )
                          }
                          className="text-sky-300 hover:underline cursor-pointer flex items-center gap-1"
                        >
                          <FolderOpen className="w-3.5 h-3.5" />
                          Open Folder
                        </button>
                      )}
                      {t.status === "downloading" && (
                        <button
                          onClick={() => invoke("cancel_media_task", { id: t.id }).then(refreshAll)}
                          className="text-rose-400 hover:underline cursor-pointer"
                        >
                          Cancel
                        </button>
                      )}
                    </div>
                  </div>
                  {t.error && <div className="text-xs text-rose-400 break-words">{t.error}</div>}
                </div>
              ))}
            </div>
          </div>
        )}

        {tab === "cloud" && (
          <div className="space-y-5">
            <div>
              <h2 className="text-2xl font-bold text-white">File Transfer & Cloud Platforms</h2>
              <p className="text-xs text-slate-400">
                Google Drive (Files, Folders &amp; Takeout), WeTransfer, SendGB, Dropbox, MediaFire, GoFile, Pixeldrain, OneDrive
              </p>
            </div>

            <form onSubmit={handleResolveCloud} className="glass-card rounded-2xl p-4 space-y-3">
              <div className="flex flex-col md:flex-row gap-3">
                <input
                  type="url"
                  required
                  value={cloudUrl}
                  onChange={(e) => setCloudUrl(e.target.value)}
                  placeholder="Paste Google Drive, Takeout, WeTransfer, SendGB, Dropbox, MediaFire, GoFile, or OneDrive link..."
                  className="flex-1 bg-slate-900/80 border border-slate-700/80 rounded-xl px-4 py-2.5 text-sm text-white outline-none focus:border-sky-500"
                />
                <select
                  value={cloudAccountId}
                  onChange={(e) => setCloudAccountId(e.target.value)}
                  className="bg-slate-900/80 border border-slate-700/80 rounded-xl px-3 py-2.5 text-xs text-slate-200 outline-none max-w-xs"
                >
                  <option value="">Auto (Public / Saved Account)</option>
                  {cloudAccounts.map((acc) => (
                    <option key={acc.id} value={acc.id}>
                      {acc.label} ({acc.provider} · {acc.authType})
                    </option>
                  ))}
                </select>
                <button
                  disabled={resolvingCloud}
                  type="submit"
                  className="bg-sky-500 hover:bg-sky-400 disabled:opacity-50 text-slate-950 font-bold px-5 py-2.5 rounded-xl text-sm cursor-pointer"
                >
                  {resolvingCloud ? "Resolving..." : "Inspect & Resolve"}
                </button>
              </div>
              {cloudError && <p className="text-xs text-rose-400">{cloudError}</p>}
            </form>

            {cloudResult?.requiresAuth && (
              <div className="glass-card rounded-2xl p-4 border border-amber-500/30 bg-amber-500/5 text-xs text-amber-200 flex items-start gap-3">
                <KeyRound className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
                <div>
                  <div className="font-bold text-amber-300 mb-0.5">Authentication Required</div>
                  <div>{cloudResult.authHint || "This file is restricted to an authorized account. Add or select an account below."}</div>
                </div>
              </div>
            )}

            {cloudResult && cloudResult.files.length > 0 && (
              <div className="space-y-3">
                {cloudResult.files.map((f, idx) => (
                  <div key={idx} className="glass-card rounded-2xl p-4 flex flex-col md:flex-row items-start md:items-center justify-between gap-4">
                    <div className="min-w-0 space-y-1">
                      <div className="flex items-center gap-2">
                        <span className="text-[10px] font-bold uppercase px-2 py-0.5 rounded-md bg-sky-500/20 text-sky-300">
                          {cloudResult.provider.replace("_", " ")}
                        </span>
                        <span className="text-[10px] font-semibold px-2 py-0.5 rounded-md bg-slate-800 text-slate-300">
                          {f.supportsRanges ? "Multi-Adapter Range Ready" : "Single Stream"}
                        </span>
                      </div>
                      <div className="font-semibold text-sm text-white truncate">{f.filename}</div>
                      <div className="text-xs text-slate-400 font-mono">
                        Size: {f.sizeBytes > 0 ? formatBytes(f.sizeBytes) : "Unknown until transfer"}
                      </div>
                    </div>
                    <button
                      onClick={() => handleStartCloudFile(f, cloudResult.provider)}
                      className="bg-emerald-500 hover:bg-emerald-400 text-slate-950 font-bold text-xs px-4 py-2.5 rounded-xl flex items-center gap-1.5 shrink-0 cursor-pointer"
                    >
                      <Download className="w-4 h-4" /> Download with Multi-Internet
                    </button>
                  </div>
                ))}
              </div>
            )}

            {/* Account Authentication Manager */}
            <div className="glass-card rounded-2xl p-5 space-y-4">
              <div className="flex items-center gap-2.5">
                <KeyRound className="w-4 h-4 text-sky-400" />
                <div>
                  <h3 className="font-bold text-sm text-white">Authorized Accounts & Credentials (100% Local)</h3>
                  <p className="text-xs text-slate-400">
                    Agar kisi private Google Drive ya restricted server file ke liye login zaroori ho, to apna OAuth Token, Browser Cookie, ya Basic Auth yahan add karein.
                  </p>
                </div>
              </div>

              <form onSubmit={handleSaveCloudAccount} className="grid grid-cols-1 md:grid-cols-2 gap-3">
                <select
                  value={accProvider}
                  onChange={(e) => setAccProvider(e.target.value)}
                  className="bg-slate-900 border border-slate-700 rounded-xl px-3 py-2 text-xs text-white"
                >
                  <option value="google_drive">Google Drive</option>
                  <option value="onedrive">OneDrive / SharePoint</option>
                  <option value="dropbox">Dropbox</option>
                  <option value="mediafire">MediaFire</option>
                  <option value="custom">Custom / Private Server</option>
                </select>
                <select
                  value={accAuthType}
                  onChange={(e) => setAccAuthType(e.target.value)}
                  className="bg-slate-900 border border-slate-700 rounded-xl px-3 py-2 text-xs text-white"
                >
                  <option value="oauth_token">OAuth 2.0 Bearer Token (Recommended for Google Drive)</option>
                  <option value="cookie">Browser Session Cookie</option>
                  <option value="basic">HTTP Basic Auth (Username + Password)</option>
                  <option value="bearer">Generic Bearer Token</option>
                </select>
                <input
                  required
                  value={accLabel}
                  onChange={(e) => setAccLabel(e.target.value)}
                  placeholder="Account Label (e.g. Umair Gmail)"
                  className="bg-slate-900 border border-slate-700 rounded-xl px-3 py-2 text-xs text-white outline-none"
                />
                {accAuthType === "basic" ? (
                  <input
                    value={accUsername}
                    onChange={(e) => setAccUsername(e.target.value)}
                    placeholder="Username"
                    className="bg-slate-900 border border-slate-700 rounded-xl px-3 py-2 text-xs text-white outline-none"
                  />
                ) : (
                  <div className="text-[11px] text-slate-400 flex items-center px-2">
                    {accAuthType === "oauth_token"
                      ? "Google Drive API v3 OAuth Bearer token paste karein."
                      : "Browser DevTools -> Request Header se Cookie string paste karein."}
                  </div>
                )}
                <input
                  required
                  type="password"
                  value={accSecret}
                  onChange={(e) => setAccSecret(e.target.value)}
                  placeholder={accAuthType === "basic" ? "Password" : "Paste Token / Cookie here..."}
                  className="md:col-span-2 bg-slate-900 border border-slate-700 rounded-xl px-3 py-2 text-xs text-white outline-none font-mono"
                />
                <div className="md:col-span-2 flex items-center justify-between">
                  <span className="text-xs text-emerald-400">{accMsg}</span>
                  <button
                    type="submit"
                    className="bg-sky-500 hover:bg-sky-400 text-slate-950 font-bold text-xs px-4 py-2 rounded-xl cursor-pointer"
                  >
                    Save Account
                  </button>
                </div>
              </form>

              {cloudAccounts.length > 0 && (
                <div className="space-y-2 pt-2 border-t border-slate-800">
                  {cloudAccounts.map((acc) => (
                    <div key={acc.id} className="flex items-center justify-between bg-slate-900/60 rounded-xl px-3.5 py-2.5 text-xs">
                      <div>
                        <span className="font-bold text-white">{acc.label}</span>
                        <span className="text-slate-400 ml-2">
                          {acc.provider} · {acc.authType} · <code className="text-sky-300">{acc.secretPreview}</code>
                        </span>
                      </div>
                      <button
                        onClick={() => invoke<CloudAccountPublic[]>("delete_cloud_account", { id: acc.id }).then(setCloudAccounts)}
                        className="text-rose-400 hover:text-rose-300 cursor-pointer"
                      >
                        <Trash2 className="w-4 h-4" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}

        {tab === "torrents" && (
          <div className="space-y-5">
            <h2 className="text-2xl font-bold text-white">Torrent Manager (librqbit)</h2>

            <form onSubmit={handleAddTorrent} className="glass-card rounded-2xl p-4 space-y-3">
              <div className="flex flex-col md:flex-row gap-3">
                <input
                  type="text"
                  required
                  value={torrentInput}
                  onChange={(e) => setTorrentInput(e.target.value)}
                  placeholder="Paste magnet:?xt=... link or path to .torrent file..."
                  className="flex-1 bg-slate-900/80 border border-slate-700/80 rounded-xl px-4 py-2.5 text-sm text-white outline-none focus:border-sky-500"
                />
                <label className="flex items-center gap-2 text-xs text-slate-300 px-2">
                  <input type="checkbox" checked={torrentSeq} onChange={(e) => setTorrentSeq(e.target.checked)} />
                  Sequential
                </label>
                <button
                  type="submit"
                  className="bg-sky-500 hover:bg-sky-400 text-slate-950 font-bold px-5 py-2.5 rounded-xl text-sm cursor-pointer"
                >
                  Add Torrent
                </button>
              </div>
              <div className="flex flex-wrap items-center gap-3 text-xs text-slate-400">
                <span>Bind Interface (for new session):</span>
                <select
                  value={torrentIface}
                  onChange={(e) => {
                    setTorrentIface(e.target.value);
                    invoke("set_torrent_adapter", { iface: e.target.value || null });
                  }}
                  className="bg-slate-900 border border-slate-700 rounded-lg px-2.5 py-1 text-slate-200"
                >
                  <option value="">OS Default Routing</option>
                  {(summary?.adapters ?? []).filter((a) => a.connected).map((a) => (
                    <option key={a.id} value={a.name}>
                      {a.name} ({a.ip})
                    </option>
                  ))}
                </select>
              </div>
              {torrentErr && <p className="text-xs text-rose-400">{torrentErr}</p>}
            </form>

            <div className="space-y-3">
              {torrents.length === 0 && (
                <div className="glass-card rounded-2xl p-10 text-center text-slate-400 text-sm">
                  No active torrents. Add a magnet link or `.torrent` file above.
                </div>
              )}
              {torrents.map((t) => {
                const pct = t.totalBytes > 0 ? Math.min(100, (t.progressBytes / t.totalBytes) * 100) : 0;
                return (
                  <div key={t.id} className="glass-card rounded-2xl p-4 space-y-2.5">
                    <div className="flex items-center justify-between gap-3">
                      <div className="min-w-0">
                        <div className="font-semibold text-sm text-white truncate">{t.name}</div>
                        <div className="text-[11px] font-mono text-slate-400">{t.infoHash}</div>
                      </div>
                      <div className="flex items-center gap-1.5">
                        <button
                          onClick={() => invoke("pause_torrent", { id: t.id }).then(refreshAll)}
                          className="p-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-amber-300 cursor-pointer"
                          title="Pause"
                        >
                          <Pause className="w-4 h-4" />
                        </button>
                        <button
                          onClick={() => invoke("resume_torrent", { id: t.id }).then(refreshAll)}
                          className="p-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-emerald-300 cursor-pointer"
                          title="Resume"
                        >
                          <Play className="w-4 h-4" />
                        </button>
                        <button
                          onClick={() => invoke("remove_torrent", { id: t.id, deleteFiles: false }).then(refreshAll)}
                          className="p-2 rounded-lg bg-slate-800 hover:bg-rose-950 text-rose-400 cursor-pointer"
                          title="Remove"
                        >
                          <Trash2 className="w-4 h-4" />
                        </button>
                      </div>
                    </div>
                    <div className="w-full bg-slate-800 h-2 rounded-full overflow-hidden">
                      <div className="h-full bg-violet-400" style={{ width: `${pct}%` }} />
                    </div>
                    <div className="flex flex-wrap justify-between text-xs text-slate-400 font-mono">
                      <span>{formatBytes(t.progressBytes)} / {formatBytes(t.totalBytes)} ({pct.toFixed(1)}%)</span>
                      <span>
                        ↓ {formatSpeedBps(t.downloadBps)} · ↑ {formatSpeedBps(t.uploadBps)} · Peers: {t.peersConnected}
                      </span>
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {tab === "network" && (
          <div className="space-y-5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <h2 className="text-2xl font-bold text-white">Network Manager</h2>
                <p className="text-xs text-slate-400">
                  Enable or disable adapters for multi-connection HTTP Range distribution
                </p>
              </div>
              <div className="flex items-center gap-3">
                <label className="flex items-center gap-2 text-xs text-slate-300 glass-card px-3 py-2 rounded-xl cursor-pointer">
                  <input
                    type="checkbox"
                    checked={autoSelect}
                    onChange={(e) => {
                      setAutoSelect(e.target.checked);
                      invoke("set_auto_select_adapters", { auto: e.target.checked });
                    }}
                  />
                  Auto Network Selection
                </label>
                <button
                  onClick={() => invoke("refresh_adapters").then(refreshAll)}
                  className="glass-card hover:bg-slate-800/80 px-3.5 py-2 rounded-xl text-xs font-semibold flex items-center gap-1.5 cursor-pointer"
                >
                  <RefreshCw className="w-3.5 h-3.5" /> Rescan
                </button>
              </div>
            </div>

            <div className="glass-card rounded-2xl p-4 text-xs text-amber-200/90 flex items-start gap-2.5 border border-amber-500/20">
              <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
              <span>
                Multron X binds parallel HTTP Range requests to each enabled adapter&apos;s local IPv4 address.
                Achieving full combined bandwidth requires servers supporting HTTP Range (206) and OS routes/metrics
                for each gateway; single-stream servers automatically fall back to the fastest healthy interface.
              </span>
            </div>

            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
              {(summary?.adapters ?? []).map((a) => (
                <div key={a.id} className="glass-card rounded-2xl p-5 space-y-3">
                  <div className="flex items-start justify-between gap-3">
                    <div className="flex items-center gap-3 min-w-0">
                      <div className="w-10 h-10 rounded-xl bg-slate-900 border border-slate-800 flex items-center justify-center shrink-0">
                        {adapterIcon(a.kind)}
                      </div>
                      <div className="min-w-0">
                        <div className="font-bold text-sm text-white truncate">{a.name}</div>
                        <div className="text-[11px] text-slate-400 truncate">{a.description || a.kind}</div>
                      </div>
                    </div>
                    <button
                      onClick={() => handleToggleAdapter(a)}
                      className={`px-3 py-1 rounded-xl text-xs font-bold cursor-pointer transition ${
                        a.enabled
                          ? "bg-emerald-500/20 text-emerald-300 border border-emerald-500/40"
                          : "bg-slate-800 text-slate-400 border border-slate-700"
                      }`}
                    >
                      {a.enabled ? "Enabled" : "Disabled"}
                    </button>
                  </div>

                  <div className="grid grid-cols-2 gap-2 text-xs text-slate-300 bg-slate-900/50 rounded-xl p-3 font-mono">
                    <div>IP: {a.ip}</div>
                    <div>GW: {a.gateway ?? "None"}</div>
                    <div>Link: {a.linkSpeedBps > 0 ? `${(a.linkSpeedBps / 1_000_000).toFixed(0)} Mbps` : "--"}</div>
                    <div>Status: {a.connected ? "Connected" : "No Gateway"}</div>
                  </div>

                  <Sparkline values={adapterHistory[a.id] ?? Array(20).fill(0)} color={a.enabled ? "#34d399" : "#64748b"} />

                  <div className="flex justify-between text-xs font-mono text-slate-400">
                    <span>Down: <strong className="text-sky-300">{formatSpeedBps(a.rxBps)}</strong></span>
                    <span>Up: <strong className="text-violet-300">{formatSpeedBps(a.txBps)}</strong></span>
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}

        {tab === "browser" && (
          <div className="space-y-5 max-w-3xl">
            <h2 className="text-2xl font-bold text-white">Browser Integration</h2>
            <div className="glass-card rounded-2xl p-6 space-y-4">
              <div className="flex items-center justify-between">
                <div>
                  <h3 className="font-bold text-base text-white">Local Secure Extension Bridge</h3>
                  <p className="text-xs text-slate-400">
                    Listens strictly on {bridge?.endpointUrl ?? "http://127.0.0.1:47890"} with Bearer Token auth
                  </p>
                </div>
                <span className="text-xs font-bold px-3 py-1 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30">
                  Active
                </span>
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-semibold text-slate-300">Pairing Token (paste in Extension Options)</label>
                <div className="flex gap-2">
                  <input
                    readOnly
                    value={bridge?.authToken ?? ""}
                    className="flex-1 bg-slate-900 border border-slate-700 rounded-xl px-3.5 py-2 text-xs font-mono text-sky-300"
                  />
                  <button
                    onClick={() => {
                      if (bridge?.authToken) {
                        navigator.clipboard.writeText(bridge.authToken);
                        setCopiedToken(true);
                        setTimeout(() => setCopiedToken(false), 2000);
                      }
                    }}
                    className="bg-sky-500 hover:bg-sky-400 text-slate-950 font-bold text-xs px-4 py-2 rounded-xl flex items-center gap-1.5 cursor-pointer"
                  >
                    <Copy className="w-3.5 h-3.5" /> {copiedToken ? "Copied" : "Copy"}
                  </button>
                </div>
              </div>

              <div className="text-xs text-slate-300 space-y-1.5 pt-2">
                <div className="font-semibold text-white">Supported Browsers:</div>
                <p className="text-slate-400">
                  {(bridge?.supportedBrowsers ?? []).join(" · ")}
                </p>
                <p className="text-slate-400 pt-1">
                  Load the unpacked extension from <code className="text-sky-300">extension/</code> in{" "}
                  <code>chrome://extensions</code> (Developer Mode) or <code>edge://extensions</code>, then paste the Pairing Token above in the extension&apos;s Options page.
                </p>
              </div>
            </div>
          </div>
        )}

        {tab === "settings" && (
          <div className="space-y-5 max-w-3xl">
            <h2 className="text-2xl font-bold text-white">Settings</h2>
            <div className="glass-card rounded-2xl p-6 space-y-5">
              <div className="space-y-1.5">
                <label className="text-xs font-semibold text-slate-300">Default Download Folder</label>
                <div className="flex gap-2">
                  <input
                    readOnly
                    value={downloadDir}
                    className="flex-1 bg-slate-900 border border-slate-700 rounded-xl px-3.5 py-2 text-xs text-slate-200"
                  />
                  <button
                    onClick={handleBrowseFolder}
                    className="bg-slate-800 hover:bg-slate-700 text-white text-xs font-semibold px-4 py-2 rounded-xl flex items-center gap-1.5 cursor-pointer"
                  >
                    <FolderOpen className="w-4 h-4" /> Browse
                  </button>
                </div>
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-semibold text-slate-300">
                  Parallel Connections per Network Adapter ({connsPerAdapter})
                </label>
                <input
                  type="range"
                  min={1}
                  max={4}
                  value={connsPerAdapter}
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    setConnsPerAdapter(v);
                    invoke("set_conns_per_adapter", { count: v });
                  }}
                  className="w-full accent-sky-400"
                />
              </div>

              <div className="pt-4 border-t border-slate-800 text-xs text-slate-400 space-y-1">
                <div className="font-bold text-white">Multron X v0.1.0</div>
                <div>
                  Developed by{" "}
                  <a
                    href="https://tech-brain.duckdns.org/"
                    onClick={(e) => {
                      e.preventDefault();
                      openUrl("https://tech-brain.duckdns.org/");
                    }}
                    className="text-sky-400 hover:text-sky-300 hover:underline font-semibold cursor-pointer"
                  >
                    TechBrain (tech-brain.duckdns.org)
                  </a>
                </div>
                <div>Licensed under GPL-3.0-or-later.</div>
                <div>Built with components/concepts from Conflux (MIT/Apache-2.0) and Multron Download Manager (GPL-3.0-or-later).</div>
              </div>
            </div>
          </div>
        )}
      </main>

      {selectedDownload && (() => {
        const d = selectedDownload;
        const pct = d.totalBytes > 0 ? Math.min(100, (d.downloadedBytes / d.totalBytes) * 100) : d.status === "completed" ? 100 : 0;
        const adaptersList: string[] = (() => {
          try {
            return JSON.parse(d.adaptersUsed || "[]");
          } catch {
            return [];
          }
        })();
        const priorityLabel = d.priority >= 3 ? "High" : d.priority === 2 ? "Normal" : "Low";
        const formatTs = (ts: number) => (ts > 0 ? new Date(ts * 1000).toLocaleString() : "—");
        return (
          <div
            onClick={() => setSelectedDownloadId(null)}
            className="fixed inset-0 z-50 bg-slate-950/75 backdrop-blur-sm flex items-center justify-center p-4"
          >
            <div
              onClick={(e) => e.stopPropagation()}
              className="glass-card w-full max-w-2xl rounded-2xl border border-slate-700/80 p-6 space-y-4 shadow-2xl"
            >
              <div className="flex items-start justify-between gap-4">
                <div className="min-w-0">
                  <div className="flex items-center gap-2 flex-wrap">
                    <h3 className="text-lg font-bold text-white break-all">{d.filename}</h3>
                    <span
                      className={`text-[11px] uppercase font-bold px-2.5 py-0.5 rounded-full ${
                        d.status === "completed"
                          ? "bg-emerald-500/20 text-emerald-300 border border-emerald-500/30"
                          : d.status === "failed"
                          ? "bg-rose-500/20 text-rose-300 border border-rose-500/30"
                          : d.status === "downloading"
                          ? "bg-sky-500/20 text-sky-300 border border-sky-500/30"
                          : "bg-amber-500/20 text-amber-300 border border-amber-500/30"
                      }`}
                    >
                      {d.status}
                    </span>
                  </div>
                  <div className="text-xs text-slate-400 mt-0.5">
                    ID: <span className="font-mono">{d.id}</span> · Category: <span className="uppercase">{d.category}</span> · Priority: {priorityLabel}
                  </div>
                </div>
                <button
                  onClick={() => setSelectedDownloadId(null)}
                  className="p-2 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 cursor-pointer shrink-0"
                  title="Close"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>

              <div className="space-y-1.5">
                <div className="w-full bg-slate-800/90 h-2.5 rounded-full overflow-hidden">
                  <div
                    className={`h-full transition-all duration-300 ${
                      d.status === "completed"
                        ? "bg-emerald-400"
                        : d.status === "failed"
                        ? "bg-rose-500"
                        : "bg-sky-400"
                    }`}
                    style={{ width: `${pct}%` }}
                  />
                </div>
                <div className="flex flex-wrap justify-between text-xs font-mono text-slate-300">
                  <span>
                    {formatBytes(d.downloadedBytes)} / {d.totalBytes > 0 ? formatBytes(d.totalBytes) : "Unknown"} ({pct.toFixed(1)}%)
                  </span>
                  <span>
                    {d.status === "downloading"
                      ? `${formatSpeedBps(d.speedBps)} · ETA ${formatEta(etaMap[d.id])}`
                      : d.status === "completed"
                      ? "100% Complete"
                      : "Transfer Idle"}
                  </span>
                </div>
              </div>

              <div className="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs bg-slate-900/60 border border-slate-800/80 rounded-xl p-4">
                <div className="md:col-span-2 space-y-1">
                  <div className="text-slate-400 font-semibold">Source URL</div>
                  <div className="flex items-center justify-between gap-2 bg-slate-950/70 rounded-lg px-3 py-2 border border-slate-800">
                    <span className="font-mono text-slate-200 break-all line-clamp-2">{d.url}</span>
                    <button
                      onClick={() => {
                        navigator.clipboard.writeText(d.url);
                        setCopiedDetailUrl(true);
                        setTimeout(() => setCopiedDetailUrl(false), 1500);
                      }}
                      className="px-2.5 py-1 rounded-md bg-slate-800 hover:bg-slate-700 text-sky-300 shrink-0 cursor-pointer flex items-center gap-1"
                    >
                      <Copy className="w-3.5 h-3.5" />
                      {copiedDetailUrl ? "Copied" : "Copy"}
                    </button>
                  </div>
                </div>

                <div className="md:col-span-2 space-y-1">
                  <div className="text-slate-400 font-semibold">Save Location</div>
                  <div className="font-mono text-slate-200 break-all bg-slate-950/70 rounded-lg px-3 py-2 border border-slate-800">
                    {d.savePath || "—"}
                  </div>
                </div>

                <div>
                  <div className="text-slate-400 font-semibold">Connection Mode</div>
                  <div className="text-slate-200 mt-0.5">
                    {d.supportsRanges ? "Multi-Adapter HTTP Range (Resumable)" : "Single Stream"}
                  </div>
                </div>

                <div>
                  <div className="text-slate-400 font-semibold">Adapters Used</div>
                  <div className="text-sky-300 font-mono mt-0.5">
                    {adaptersList.length > 0 ? adaptersList.join(", ") : "Default"}
                  </div>
                </div>

                <div>
                  <div className="text-slate-400 font-semibold">Created At</div>
                  <div className="text-slate-200 font-mono mt-0.5">{formatTs(d.createdAt)}</div>
                </div>

                <div>
                  <div className="text-slate-400 font-semibold">Last Updated</div>
                  <div className="text-slate-200 font-mono mt-0.5">{formatTs(d.updatedAt)}</div>
                </div>

                {d.sha256 && (
                  <div className="md:col-span-2">
                    <div className="text-slate-400 font-semibold">SHA-256 Checksum</div>
                    <div className="font-mono text-emerald-300 break-all mt-0.5">{d.sha256}</div>
                  </div>
                )}
              </div>

              {d.error && (
                <div className="text-xs text-rose-300 bg-rose-950/40 border border-rose-500/30 rounded-xl px-3.5 py-2.5 break-words">
                  Error: {d.error}
                </div>
              )}

              {detailActionError && (
                <div className="text-xs text-rose-300 bg-rose-950/40 border border-rose-500/30 rounded-xl px-3.5 py-2.5 break-words">
                  {detailActionError}
                </div>
              )}

              <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-slate-800">
                <div className="flex flex-wrap items-center gap-2">
                  {d.status === "completed" && d.savePath && (
                    <button
                      onClick={() =>
                        invoke("open_downloaded_file", { path: d.savePath }).catch((err) =>
                          setDetailActionError(String(err))
                        )
                      }
                      className="px-4 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-slate-950 font-bold text-xs cursor-pointer flex items-center gap-1.5"
                    >
                      <ExternalLink className="w-3.5 h-3.5" />
                      Open File
                    </button>
                  )}
                  {d.savePath && (
                    <button
                      onClick={() =>
                        invoke("open_path_in_explorer", { path: d.savePath, selectFile: true }).catch(
                          (err) => setDetailActionError(String(err))
                        )
                      }
                      className="px-4 py-2 rounded-xl bg-sky-500/20 hover:bg-sky-500/30 text-sky-300 border border-sky-500/30 font-semibold text-xs cursor-pointer flex items-center gap-1.5"
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                      Open Folder
                    </button>
                  )}
                  {d.status === "downloading" ? (
                    <button
                      onClick={() => invoke("pause_download", { id: d.id }).then(refreshAll)}
                      className="px-4 py-2 rounded-xl bg-amber-500/20 hover:bg-amber-500/30 text-amber-300 border border-amber-500/30 font-semibold text-xs cursor-pointer flex items-center gap-1.5"
                    >
                      <Pause className="w-3.5 h-3.5" />
                      Pause
                    </button>
                  ) : d.status !== "completed" ? (
                    <button
                      onClick={() => {
                        if (d.category === "media") {
                          setMediaUrl(d.url);
                          setSelectedDownloadId(null);
                          setTab("media");
                        } else {
                          invoke("resume_download", { id: d.id })
                            .then(refreshAll)
                            .catch((err) => setDetailActionError(String(err)));
                        }
                      }}
                      className="px-4 py-2 rounded-xl bg-emerald-500/20 hover:bg-emerald-500/30 text-emerald-300 border border-emerald-500/30 font-semibold text-xs cursor-pointer flex items-center gap-1.5"
                    >
                      <Play className="w-3.5 h-3.5" />
                      {d.category === "media" ? "Re-open in Video Downloader" : "Resume / Retry"}
                    </button>
                  ) : null}
                </div>

                <div className="flex items-center gap-2">
                  <button
                    onClick={() => {
                      setSelectedDownloadId(null);
                      invoke("delete_download", { id: d.id }).then(refreshAll);
                    }}
                    className="px-3.5 py-2 rounded-xl bg-rose-950/60 hover:bg-rose-900/70 text-rose-300 border border-rose-500/30 font-semibold text-xs cursor-pointer flex items-center gap-1.5"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    Delete
                  </button>
                  <button
                    onClick={() => setSelectedDownloadId(null)}
                    className="px-4 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-200 font-semibold text-xs cursor-pointer"
                  >
                    Close
                  </button>
                </div>
              </div>
            </div>
          </div>
        );
      })()}
    </div>
  );
}
