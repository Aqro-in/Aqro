type WsMessageListener = (data: any) => void;

class WebSocketClient {
  private ws: WebSocket | null = null;
  private listeners: Set<WsMessageListener> = new Set();
  private reconnectTimer: any = null;
  private pendingQueue: any[] = [];
  private isConnecting = false;

  constructor() {
    this.connect();
  }

  public connect() {
    if (this.ws && (this.ws.readyState === WebSocket.OPEN || this.ws.readyState === WebSocket.CONNECTING)) {
      return;
    }

    this.isConnecting = true;
    const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    const isViteDev = window.location.port === '5173';
    const host = (isViteDev || window.location.protocol === 'file:' || !window.location.host)
      ? '127.0.0.1:45678'
      : window.location.host;
    const wsUrl = `${protocol}//${host}/ws`;


    try {
      this.ws = new WebSocket(wsUrl);

      this.ws.onopen = () => {
        this.isConnecting = false;
        // Flush pending messages
        while (this.pendingQueue.length > 0) {
          const msg = this.pendingQueue.shift();
          this.send(msg);
        }
      };

      this.ws.onmessage = (event) => {
        try {
          const parsed = JSON.parse(event.data);
          this.listeners.forEach((listener) => listener(parsed));
        } catch (e) {
          console.error('Failed to parse WS message:', e);
        }
      };

      this.ws.onclose = () => {
        this.isConnecting = false;
        this.scheduleReconnect();
      };

      this.ws.onerror = (err) => {
        console.warn('WebSocket error, will reconnect:', err);
        this.ws?.close();
      };
    } catch (e) {
      console.error('WebSocket connection error:', e);
      this.scheduleReconnect();
    }
  }

  private scheduleReconnect() {
    if (this.reconnectTimer) return;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this.connect();
    }, 2000);
  }

  public send(msg: any) {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify(msg));
    } else {
      this.pendingQueue.push(msg);
      if (!this.isConnecting) {
        this.connect();
      }
    }
  }

  public subscribe(listener: WsMessageListener) {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  public sendPtyInput(sessionId: string, data: string) {
    this.send({
      type: 'pty:input',
      sessionId,
      data,
    });
  }

  public sendPtyResize(sessionId: string, cols: number, rows: number) {
    this.send({
      type: 'pty:resize',
      sessionId,
      cols,
      rows,
    });
  }

  public watchCwd(cwd: string) {
    this.send({
      type: 'watch:cwd',
      cwd,
    });
  }
}

export const wsClient = new WebSocketClient();
