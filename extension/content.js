(function () {
  const DIRECT_EXT = /\.(zip|rar|7z|tar|gz|xz|exe|msi|iso|img|dmg|apk|pdf|mp4|mkv|webm|mp3|flac|wav|bin)(\?|$)/i;

  function injectYouTubeButton() {
    if (!location.hostname.includes("youtube.com") || !location.pathname.startsWith("/watch")) return;
    if (document.getElementById("multronx-yt-btn")) return;

    const host = document.querySelector("#above-the-fold #top-level-buttons-computed") || document.body;
    const btn = document.createElement("button");
    btn.id = "multronx-yt-btn";
    btn.className = "multronx-float-btn";
    btn.textContent = "⬇ Multron X";
    btn.title = "Send page URL to Multron X";
    btn.onclick = () => {
      chrome.runtime.sendMessage({ type: "MX_SEND_URL", url: location.href }, (res) => {
        if (res && res.ok) {
          btn.textContent = "✓ Queued";
          setTimeout(() => (btn.textContent = "⬇ Multron X"), 2500);
        } else {
          alert("Multron X: " + (res?.error || "Desktop app not reachable"));
        }
      });
    };
    host.appendChild(btn);
  }

  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (msg.type === "MX_SCAN_LINKS") {
      const urls = new Set();
      document.querySelectorAll("a[href]").forEach((a) => {
        if (DIRECT_EXT.test(a.href)) urls.add(a.href);
      });
      document.querySelectorAll("video[src], audio[src], source[src]").forEach((el) => {
        if (el.src && el.src.startsWith("http")) urls.add(el.src);
      });
      sendResponse({ urls: Array.from(urls) });
    }
  });

  injectYouTubeButton();
  setInterval(injectYouTubeButton, 2500);
})();
