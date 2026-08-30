import React, { useEffect, useRef, useState, useCallback } from 'react';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { SearchAddon } from '@xterm/addon-search';
import {
  Search,
  ChevronUp,
  ChevronDown,
  X,
  RotateCcw,
  ZoomIn,
  ZoomOut,
  Eraser,
  CaseSensitive,
  Regex,
  WholeWord,
} from 'lucide-react';
import { wsClient } from '../services/websocket';
import { fetchSessionBuffer } from '../services/api';

interface TerminalPaneProps {
  sessionId: string;
  isActive: boolean;
  onFocus?: () => void;
  onRestart?: () => void;
  onExit?: (exitCode: number) => void;
}

export const TerminalPane: React.FC<TerminalPaneProps> = ({
  sessionId,
  isActive,
  onFocus,
  onRestart,
  onExit,
}) => {
  const terminalRef = useRef<HTMLDivElement>(null);
  const xtermInstance = useRef<Terminal | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const searchAddonRef = useRef<SearchAddon | null>(null);

  // Search State
  const [isSearchOpen, setIsSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const [matchCase, setMatchCase] = useState(false);
  const [matchWholeWord, setMatchWholeWord] = useState(false);
  const [useRegex, setUseRegex] = useState(false);
  const [hasMatches, setHasMatches] = useState<boolean | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);

  // Terminal customization
  const [fontSize, setFontSize] = useState<number>(13);
  const [isProcessExited, setIsProcessExited] = useState<boolean>(false);
  const [exitCode, setExitCode] = useState<number | null>(null);

  const performSearch = useCallback(
    (direction: 'next' | 'prev', queryStr = searchQuery) => {
      if (!searchAddonRef.current || !queryStr) return;
      const options = {
        regex: useRegex,
        wholeWord: matchWholeWord,
        caseSensitive: matchCase,
        incremental: direction === 'next',
      };

      let found = false;
      if (direction === 'next') {
        found = searchAddonRef.current.findNext(queryStr, options);
      } else {
        found = searchAddonRef.current.findPrevious(queryStr, options);
      }
      setHasMatches(found);
    },
    [searchQuery, useRegex, matchWholeWord, matchCase]
  );

  const closeSearch = useCallback(() => {
    setIsSearchOpen(false);
    setSearchQuery('');
    setHasMatches(null);
    if (searchAddonRef.current) {
      searchAddonRef.current.clearDecorations();
    }
    xtermInstance.current?.focus();
  }, []);

  const handleClearTerminal = useCallback(() => {
    if (xtermInstance.current) {
      xtermInstance.current.clear();
      xtermInstance.current.focus();
    }
  }, []);

  const handleZoom = useCallback((delta: number) => {
    setFontSize((prev) => {
      const next = Math.max(9, Math.min(22, prev + delta));
      if (xtermInstance.current) {
        xtermInstance.current.options.fontSize = next;
        fitAddonRef.current?.fit();
      }
      return next;
    });
  }, []);

  useEffect(() => {
    if (!terminalRef.current) return;

    // Create xterm instance with Hyprland cyberpunk dark theme
    const term = new Terminal({
      cursorBlink: true,
      cursorStyle: 'bar',
      fontFamily: '"JetBrains Mono", "Fira Code", "Cascadia Code", monospace',
      fontSize,
      lineHeight: 1.25,
      letterSpacing: 0,
      theme: {
        background: '#0a0d14',
        foreground: '#e2e8f0',
        cursor: '#00f5d4',
        cursorAccent: '#0a0d14',
        selectionBackground: 'rgba(0, 245, 212, 0.28)',
        selectionInactiveBackground: 'rgba(0, 245, 212, 0.15)',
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
      scrollback: 10000,
    });

    const fitAddon = new FitAddon();
    const searchAddon = new SearchAddon();

    term.loadAddon(fitAddon);
    term.loadAddon(searchAddon);
    term.open(terminalRef.current);

    xtermInstance.current = term;
    fitAddonRef.current = fitAddon;
    searchAddonRef.current = searchAddon;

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

    // Custom Key Listeners inside terminal (Ctrl+F for search)
    term.attachCustomKeyEventHandler((e) => {
      if ((e.ctrlKey || e.metaKey) && (e.key === 'f' || e.key === 'F') && e.type === 'keydown') {
        e.preventDefault();
        setIsSearchOpen((prev) => {
          const next = !prev;
          if (next) {
            setTimeout(() => searchInputRef.current?.focus(), 50);
          }
          return next;
        });
        return false;
      }
      return true;
    });

    // Subscribe to WebSocket PTY output
    const unsubscribeWs = wsClient.subscribe((msg) => {
      if (msg.type === 'pty:data' && msg.sessionId === sessionId) {
        term.write(msg.data);
      } else if (msg.type === 'pty:exit' && msg.sessionId === sessionId) {
        setIsProcessExited(true);
        setExitCode(msg.exitCode ?? 0);
        term.write('\r\n\x1b[90m[Process exited with code ' + msg.exitCode + ']\x1b[0m\r\n');
        onExit?.(msg.exitCode ?? 0);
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
  }, [sessionId, onExit]);

  // Focus terminal when active and search not focused
  useEffect(() => {
    if (isActive && xtermInstance.current && !isSearchOpen) {
      xtermInstance.current.focus();
    }
  }, [isActive, isSearchOpen]);

  // Update search on options change
  useEffect(() => {
    if (isSearchOpen && searchQuery) {
      performSearch('next', searchQuery);
    }
  }, [matchCase, matchWholeWord, useRegex, isSearchOpen, performSearch, searchQuery]);

  return (
    <div className="relative w-full h-full bg-[#0a0d14] overflow-hidden select-text group/terminal">
      {/* Terminal Viewport */}
      <div
        ref={terminalRef}
        onClick={onFocus}
        className="w-full h-full overflow-hidden"
      />

      {/* Floating In-Pane Search Bar Overlay */}
      {isSearchOpen && (
        <div className="absolute top-2 right-4 z-30 flex items-center gap-1.5 p-1.5 rounded-lg bg-[#0c0f18]/95 border border-accent-cyan/40 shadow-2xl backdrop-blur-md animate-slide-down font-mono text-xs">
          <Search className="w-3.5 h-3.5 text-accent-cyan ml-1 flex-shrink-0" />

          <input
            ref={searchInputRef}
            type="text"
            value={searchQuery}
            onChange={(e) => {
              const val = e.target.value;
              setSearchQuery(val);
              performSearch('next', val);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                if (e.shiftKey) {
                  performSearch('prev');
                } else {
                  performSearch('next');
                }
              } else if (e.key === 'Escape') {
                e.preventDefault();
                closeSearch();
              }
            }}
            placeholder="Find in terminal..."
            className="w-44 px-2 py-1 bg-bg-base border border-border-subtle rounded text-xs font-mono text-fg-primary placeholder-fg-dim focus:outline-none focus:border-accent-cyan"
          />

          {/* Matches status */}
          {searchQuery && (
            <span
              className={`text-[10px] px-1 font-bold ${
                hasMatches === false ? 'text-accent-rose' : 'text-accent-cyan'
              }`}
            >
              {hasMatches === false ? '0' : 'found'}
            </span>
          )}

          {/* Search Controls */}
          <div className="flex items-center gap-0.5 border-l border-border-subtle pl-1.5">
            <button
              onClick={() => performSearch('prev')}
              title="Previous Match (Shift+Enter)"
              className="p-1 hover:bg-bg-hover hover:text-accent-cyan rounded text-fg-muted transition-colors"
            >
              <ChevronUp className="w-3.5 h-3.5" />
            </button>

            <button
              onClick={() => performSearch('next')}
              title="Next Match (Enter)"
              className="p-1 hover:bg-bg-hover hover:text-accent-cyan rounded text-fg-muted transition-colors"
            >
              <ChevronDown className="w-3.5 h-3.5" />
            </button>

            {/* Match Case */}
            <button
              onClick={() => setMatchCase((prev) => !prev)}
              title="Match Case"
              className={`p-1 rounded transition-colors text-[11px] font-bold ${
                matchCase ? 'bg-accent-cyan/20 text-accent-cyan' : 'text-fg-dim hover:text-fg-primary'
              }`}
            >
              <CaseSensitive className="w-3.5 h-3.5" />
            </button>

            {/* Whole Word */}
            <button
              onClick={() => setMatchWholeWord((prev) => !prev)}
              title="Match Whole Word"
              className={`p-1 rounded transition-colors text-[11px] font-bold ${
                matchWholeWord ? 'bg-accent-cyan/20 text-accent-cyan' : 'text-fg-dim hover:text-fg-primary'
              }`}
            >
              <WholeWord className="w-3.5 h-3.5" />
            </button>

            {/* Use Regex */}
            <button
              onClick={() => setUseRegex((prev) => !prev)}
              title="Use Regular Expression"
              className={`p-1 rounded transition-colors text-[11px] font-bold ${
                useRegex ? 'bg-accent-cyan/20 text-accent-cyan' : 'text-fg-dim hover:text-fg-primary'
              }`}
            >
              <Regex className="w-3.5 h-3.5" />
            </button>

            {/* Close Search */}
            <button
              onClick={closeSearch}
              title="Close Search (Esc)"
              className="p-1 hover:bg-bg-hover hover:text-accent-rose rounded text-fg-dim transition-colors ml-0.5"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      )}

      {/* Process Exited Overlay Banner with Instant Restart Button */}
      {isProcessExited && (
        <div className="absolute bottom-3 left-3 right-3 z-20 flex items-center justify-between px-3 py-2 rounded-lg bg-[#0f121d]/90 border border-accent-amber/40 shadow-xl backdrop-blur-md font-mono text-xs">
          <div className="flex items-center gap-2 text-fg-muted">
            <span className="w-2 h-2 rounded-full bg-accent-amber animate-pulse" />
            <span>Process terminated (exit code: {exitCode})</span>
          </div>

          {onRestart && (
            <button
              onClick={() => {
                setIsProcessExited(false);
                onRestart();
              }}
              className="flex items-center gap-1.5 px-3 py-1 rounded-md bg-accent-cyan/15 hover:bg-accent-cyan/25 border border-accent-cyan/40 text-accent-cyan text-xs font-bold transition-all shadow-sm active:scale-95"
            >
              <RotateCcw className="w-3 h-3" />
              <span>Restart Session</span>
            </button>
          )}
        </div>
      )}

      {/* Floating Bottom-Right Quick Action Bar (Search toggle, Clear buffer, Zoom) */}
      <div className="absolute bottom-2 right-2 z-10 flex items-center gap-1 p-1 rounded-md bg-[#0c0f18]/80 border border-border-subtle opacity-0 group-hover/terminal:opacity-100 transition-opacity backdrop-blur-sm shadow-sm">
        <button
          onClick={() => {
            setIsSearchOpen(true);
            setTimeout(() => searchInputRef.current?.focus(), 50);
          }}
          title="Find in Terminal (Ctrl+F)"
          className="p-1 hover:bg-bg-hover hover:text-accent-cyan rounded text-fg-dim transition-colors"
        >
          <Search className="w-3 h-3" />
        </button>

        <button
          onClick={handleClearTerminal}
          title="Clear Terminal Display"
          className="p-1 hover:bg-bg-hover hover:text-accent-amber rounded text-fg-dim transition-colors"
        >
          <Eraser className="w-3 h-3" />
        </button>

        <button
          onClick={() => handleZoom(1)}
          title="Zoom In (Increase Font Size)"
          className="p-1 hover:bg-bg-hover hover:text-accent-cyan rounded text-fg-dim transition-colors"
        >
          <ZoomIn className="w-3 h-3" />
        </button>

        <button
          onClick={() => handleZoom(-1)}
          title="Zoom Out (Decrease Font Size)"
          className="p-1 hover:bg-bg-hover hover:text-accent-cyan rounded text-fg-dim transition-colors"
        >
          <ZoomOut className="w-3 h-3" />
        </button>
      </div>
    </div>
  );
};
