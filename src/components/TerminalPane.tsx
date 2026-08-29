import React, { useEffect, useRef } from 'react';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { wsClient } from '../services/websocket';
import { fetchSessionBuffer } from '../services/api';

interface TerminalPaneProps {
  sessionId: string;
  isActive: boolean;
  onFocus?: () => void;
}

export const TerminalPane: React.FC<TerminalPaneProps> = ({
  sessionId,
  isActive,
  onFocus,
}) => {
  const terminalRef = useRef<HTMLDivElement>(null);
  const xtermInstance = useRef<Terminal | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);

  useEffect(() => {
    if (!terminalRef.current) return;

    // Create xterm instance with Hyprland dark theme
    const term = new Terminal({
      cursorBlink: true,
      cursorStyle: 'bar',
      fontFamily: '"JetBrains Mono", "Fira Code", monospace',
      fontSize: 13,
      lineHeight: 1.25,
      letterSpacing: 0,
      theme: {
        background: '#0a0d14',
        foreground: '#e2e8f0',
        cursor: '#00f5d4',
        cursorAccent: '#0a0d14',
        selectionBackground: 'rgba(0, 245, 212, 0.25)',
        black: '#0a0d14',
        red: '#f43f5e',
        green: '#10b981',
        yellow: '#f59e0b',
        blue: '#3b82f6',
        magenta: '#8b5cf6',
        cyan: '#06b6d4',
        white: '#cbd5e1',
        brightBlack: '#475569',
        brightRed: '#fb7185',
        brightGreen: '#34d399',
        brightYellow: '#fbbf24',
        brightBlue: '#60a5fa',
        brightMagenta: '#a78bfa',
        brightCyan: '#22d3ee',
        brightWhite: '#f8fafc',
      },
      allowTransparency: true,
      scrollback: 5000,
    });

    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.open(terminalRef.current);

    xtermInstance.current = term;
    fitAddonRef.current = fitAddon;

    // Fetch initial replay buffer
    fetchSessionBuffer(sessionId)
      .then((buf) => {
        if (buf) {
          term.write(buf);
        }
      })
      .catch((e) => console.warn('Failed to load initial buffer:', e));

    // Handle user input
    const onDataDisposable = term.onData((data) => {
      wsClient.sendPtyInput(sessionId, data);
    });

    // Subscribe to WebSocket PTY output
    const unsubscribeWs = wsClient.subscribe((msg) => {
      if (msg.type === 'pty:data' && msg.sessionId === sessionId) {
        term.write(msg.data);
      } else if (msg.type === 'pty:exit' && msg.sessionId === sessionId) {
        term.write('\r\n\x1b[90m[Process exited with code ' + msg.exitCode + ']\x1b[0m\r\n');
      }
    });

    // Resize observer to auto-fit terminal on layout split or window resize
    const resizeObserver = new ResizeObserver(() => {
      try {
        fitAddon.fit();
        if (term.cols && term.rows) {
          wsClient.sendPtyResize(sessionId, term.cols, term.rows);
        }
      } catch (e) {
        // ignore fit during unmount/hidden transitions
      }
    });

    resizeObserver.observe(terminalRef.current);

    // Initial fit
    setTimeout(() => {
      try {
        fitAddon.fit();
        if (term.cols && term.rows) {
          wsClient.sendPtyResize(sessionId, term.cols, term.rows);
        }
      } catch {
        // ignore
      }
    }, 50);

    return () => {
      onDataDisposable.dispose();
      unsubscribeWs();
      resizeObserver.disconnect();
      term.dispose();
    };
  }, [sessionId]);

  // Focus terminal when active
  useEffect(() => {
    if (isActive && xtermInstance.current) {
      xtermInstance.current.focus();
    }
  }, [isActive]);

  return (
    <div
      ref={terminalRef}
      onClick={onFocus}
      className="w-full h-full bg-[#0a0d14] overflow-hidden select-text"
    />
  );
};
