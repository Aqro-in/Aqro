const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('aqroDesktop', {
  isElectron: true,
  platform: process.platform,
  openDirectoryDialog: (defaultPath) => ipcRenderer.invoke('dialog:openDirectory', defaultPath),
});
