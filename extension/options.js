chrome.storage.local.get(["mxPort", "mxToken"], (res) => {
  if (res.mxPort) document.getElementById("port").value = res.mxPort;
  if (res.mxToken) document.getElementById("token").value = res.mxToken;
});

document.getElementById("save").addEventListener("click", () => {
  const mxPort = Number(document.getElementById("port").value) || 47890;
  const mxToken = document.getElementById("token").value.trim();
  chrome.storage.local.set({ mxPort, mxToken }, () => {
    document.getElementById("msg").textContent = "Saved! Ready to send downloads to Multron X.";
  });
});
