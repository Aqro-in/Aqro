const { app, BrowserWindow, shell, ipcMain, dialog } = require('electron');
const path = require('path');
const fs = require('fs');
const http = require('http');
const { spawn } = require('child_process');

let mainWindow = null;
let serverProcess = null;

// Native Folder Picker IPC Handler
ipcMain.handle('dialog:openDirectory', async (event, defaultPath) => {
  const focusedWin = BrowserWindow.getFocusedWindow() || mainWindow;
  const result = await dialog.showOpenDialog(focusedWin, {
    properties: ['openDirectory', 'createDirectory'],
    defaultPath: defaultPath || undefined,
    title: 'Select Project Directory',
  });
  if (result.canceled || !result.filePaths.length) {
    return null;
  }
  return result.filePaths[0];
});

const PORT = 45678;
const SERVER_URL = `http://127.0.0.1:${PORT}`;
const isDev = process.env.NODE_ENV === 'development' || !app.isPackaged;

// Helper to check if server is responding
function checkServerReady(timeoutMs = 10000) {
  const startTime = Date.now();
  let resolved = false;
  return new Promise((resolve) => {
    function tryPing() {
      if (resolved) return;
      const req = http.get(`${SERVER_URL}/api/health`, (res) => {
        if (res.statusCode === 200 && !resolved) {
          resolved = true;
          resolve(true);
        } else {
          retry();
        }
      });

      req.on('error', () => {
        retry();
      });

      req.setTimeout(800, () => {
        req.destroy();
        retry();
      });

      function retry() {
        if (resolved) return;
        if (Date.now() - startTime > timeoutMs) {
          resolved = true;
          resolve(false);
        } else {
          setTimeout(tryPing, 200);
        }
      }
    }

    tryPing();
  });
}

function isViteRunning() {
  return new Promise((resolve) => {
    const req = http.get('http://localhost:5173', (res) => {
      resolve(true);
    });
    req.on('error', () => resolve(false));
    req.setTimeout(400, () => {
      req.destroy();
      resolve(false);
    });
  });
}

function startBackendServer() {
  console.log('[Aqro Electron] Starting local backend server...');

  const possiblePaths = [
    path.join(__dirname, '..', 'dist-server', 'index.cjs'),
    path.join(process.resourcesPath, 'app', 'dist-server', 'index.cjs'),
    path.join(process.resourcesPath, 'dist-server', 'index.cjs'),
    path.join(app.getAppPath(), 'dist-server', 'index.cjs'),
  ];
  const prodServer = possiblePaths.find(p => fs.existsSync(p)) || possiblePaths[0];

  try {
    console.log('[Aqro Electron] Loading backend server from:', prodServer);
    require(prodServer);
    console.log('[Aqro Electron] Backend server initialized in-process.');
  } catch (err) {
    console.error('[Aqro Electron] Failed to start backend server in-process:', err);
  }
}

async function createWindow(viteActive = false) {
  const iconPath = path.join(__dirname, '..', 'public', 'icon.ico');

  mainWindow = new BrowserWindow({
    width: 1440,
    height: 900,
    minWidth: 960,
    minHeight: 600,
    backgroundColor: '#07090e',
    title: 'Aqro — CLI Agent Orchestrator',
    autoHideMenuBar: true,
    show: true,
    icon: iconPath,
    webPreferences: {
      preload: path.join(__dirname, 'preload.cjs'),
      nodeIntegration: false,
      contextIsolation: true,
      sandbox: false,
    },
  });

  // Toggle devtools on F12
  mainWindow.webContents.on('before-input-event', (event, input) => {
    if (input.key === 'F12' && input.type === 'keyDown') {
      mainWindow.webContents.toggleDevTools();
    }
  });

  const isReady = await checkServerReady(8000);
  console.log('[Aqro Electron] Backend ready status:', isReady);

  if (viteActive) {
    await mainWindow.loadURL('http://localhost:5173');
  } else {
    await mainWindow.loadURL(SERVER_URL);
  }

  mainWindow.focus();

  mainWindow.webContents.setWindowOpenHandler(({ url }) => {
    if (url.startsWith('http:') || url.startsWith('https:')) {
      shell.openExternal(url);
      return { action: 'deny' };
    }
    return { action: 'allow' };
  });

  mainWindow.on('closed', () => {
    mainWindow = null;
  });
}

// Single instance lock
const gotTheLock = app.requestSingleInstanceLock();
if (!gotTheLock) {
  app.quit();
} else {
  app.on('second-instance', () => {
    if (mainWindow) {
      if (mainWindow.isMinimized()) mainWindow.restore();
      mainWindow.focus();
    }
  });

  app.whenReady().then(async () => {
    const viteActive = await isViteRunning();
    const isUp = await checkServerReady(800);
    if (!isUp) {
      startBackendServer();
    }
    await createWindow(viteActive);

    app.on('activate', () => {
      if (BrowserWindow.getAllWindows().length === 0) {
        createWindow();
      }
    });
  });

  app.on('window-all-closed', () => {
    if (serverProcess) {
      try {
        if (process.platform === 'win32') {
          spawn('taskkill', ['/pid', String(serverProcess.pid), '/f', '/t']);
        } else {
          serverProcess.kill('SIGTERM');
        }
      } catch (e) {
        console.error('Error killing backend server:', e);
      }
    }
    if (process.platform !== 'darwin') {
      app.quit();
    }
  });

  app.on('will-quit', () => {
    if (serverProcess) {
      try {
        if (process.platform === 'win32') {
          spawn('taskkill', ['/pid', String(serverProcess.pid), '/f', '/t']);
        } else {
          serverProcess.kill('SIGTERM');
        }
      } catch (e) {}
    }
  });
}
