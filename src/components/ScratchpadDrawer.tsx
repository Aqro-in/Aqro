import React, { useState, useEffect, useCallback } from 'react';
import {
  X,
  FileEdit,
  Send,
  Copy,
  Check,
  Trash2,
  Sparkles,
  BookOpen,
  HelpCircle,
  Save,
  Terminal,
  Shield,
  Zap,
  TestTube2,
  Layers,
} from 'lucide-react';
import { fetchScratchpad, saveScratchpad } from '../services/api';
import { wsClient } from '../services/websocket';

interface ScratchpadDrawerProps {
  isOpen: boolean;
  onClose: () => void;
  activePaneId: string | null;
  activeSessionId: string | null;
  onSendToTerminal: (text: string) => void;
}

interface PromptPreset {
  id: string;
  title: string;
  category: string;
  icon: React.ReactNode;
  content: string;
}

const PROMPT_PRESETS: PromptPreset[] = [
  {
    id: 'bug-diagnosis',
    title: 'Root-Cause Bug Diagnosis',
    category: 'Debugging',
    icon: <HelpCircle className="w-3.5 h-3.5 text-accent-error" />,
    content: `Diagnose and fix the bug in this codebase:
1. Reproduce and identify the root cause with minimal reproduction steps.
2. Check for race conditions, unhandled promise rejections, memory leaks, or type mismatches.
3. Formulate a fix following clean architecture principles.
4. Run verification tests and confirm all edge cases are resolved.`,
  },
  {
    id: 'security-audit',
    title: 'OWASP & Security Audit',
    category: 'Security',
    icon: <Shield className="w-3.5 h-3.5 text-accent-amber" />,
    content: `Perform a comprehensive security audit on this module:
1. Audit against OWASP Top 10 (SSRF, SQLi, Command Injection, XSS, CSRF, IDOR).
2. Scan for hardcoded credentials, API keys, or unvalidated user inputs.
3. Review cryptographic primitives and authentication token handling.
4. Provide concrete remediations with code patches.`,
  },
  {
    id: 'performance-opt',
    title: 'Performance & Latency Optimization',
    category: 'Performance',
    icon: <Zap className="w-3.5 h-3.5 text-accent-primary" />,
    content: `Analyze and optimize performance for high throughput and low latency:
1. Profile hotspots, excessive allocations, and N+1 query bottlenecks.
2. Implement memoization, caching, or batched I/O pipelines.
3. Reduce CPU/memory overhead and bundle size footprints.
4. Benchmark before and after to prove latency gains.`,
  },
  {
    id: 'tdd-suite',
    title: 'TDD Unit & Integration Tests',
    category: 'Testing',
    icon: <TestTube2 className="w-3.5 h-3.5 text-accent-success" />,
    content: `Implement robust unit and integration test coverage using TDD:
1. Write failing test specifications covering happy paths and boundary edge cases.
2. Implement clean minimal logic to pass all test cases.
3. Refactor code while keeping the test suite green.
4. Verify mock boundaries and ensure deterministic test runs.`,
  },
  {
    id: 'clean-refactor',
    title: 'Clean Architecture & SOLID Refactor',
    category: 'Architecture',
    icon: <Layers className="w-3.5 h-3.5 text-accent-secondary" />,
    content: `Refactor this module adhering to SOLID and Clean Architecture principles:
1. Deconstruct monolithic spaghetti code into single-responsibility modules.
2. Decouple dependencies using interfaces and dependency injection.
3. Enforce strict type safety and eliminate type casts or 'any'.
4. Ensure full backward compatibility without breaking existing APIs.`,
  },
];

export const ScratchpadDrawer: React.FC<ScratchpadDrawerProps> = ({
  isOpen,
  onClose,
  activePaneId,
  activeSessionId,
  onSendToTerminal,
}) => {
  const [content, setContent] = useState<string>('');
  const [activeTab, setActiveTab] = useState<'editor' | 'presets'>('editor');
  const [copied, setCopied] = useState<boolean>(false);
  const [isSaving, setIsSaving] = useState<boolean>(false);
  const [saveIndicator, setSaveIndicator] = useState<boolean>(false);

  const loadContent = useCallback(async () => {
    try {
      const serverContent = await fetchScratchpad();
      setContent(serverContent || '');
    } catch {
      try {
        const local = localStorage.getItem('aqro_scratchpad') || '';
        setContent(local);
      } catch {}
    }
  }, []);

  useEffect(() => {
    if (isOpen) {
      loadContent();
    }
  }, [isOpen, loadContent]);

  // Subscribe to live scratchpad changes from other windows/panes
  useEffect(() => {
    const unsub = wsClient.subscribe((msg) => {
      if (msg.type === 'scratchpad:changed' && typeof msg.content === 'string') {
        setContent(msg.content);
      }
    });
    return unsub;
  }, []);

  // Debounced auto-save
  useEffect(() => {
    if (!isOpen) return;
    try {
      localStorage.setItem('aqro_scratchpad', content);
    } catch {}

    const timer = setTimeout(async () => {
      setIsSaving(true);
      try {
        await saveScratchpad(content);
        setSaveIndicator(true);
        setTimeout(() => setSaveIndicator(false), 1500);
      } catch (e) {
        console.warn('Failed to auto-save scratchpad:', e);
      } finally {
        setIsSaving(false);
      }
    }, 800);

    return () => clearTimeout(timer);
  }, [content, isOpen]);

  const handleCopy = () => {
    if (!content) return;
    navigator.clipboard.writeText(content);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };

  const handleSendToActiveTerminal = () => {
    if (!content.trim()) return;
    onSendToTerminal(content);
    onClose();
  };

  const handleInsertPreset = (preset: PromptPreset) => {
    setContent((prev) => (prev ? `${prev}\n\n${preset.content}` : preset.content));
    setActiveTab('editor');
  };

  if (!isOpen) return null;

  return (
    <aside className="fixed inset-y-0 right-0 w-96 max-w-full bg-[#0d101a] border-l border-border-subtle shadow-2xl flex flex-col font-sans select-none z-50 animate-slide-left">
      {/* Header */}
      <div className="flex items-center justify-between px-4 h-12 border-b border-border-subtle bg-[#080a10]">
        <div className="flex items-center gap-2">
          <div className="p-1 rounded bg-accent-primary/15 border border-accent-primary/30 text-accent-primary">
            <FileEdit className="w-3.5 h-3.5" />
          </div>
          <div>
            <h3 className="text-xs font-bold text-fg-primary font-mono tracking-wider">
              AGENT SCRATCHPAD
            </h3>
            <span className="text-[10px] text-fg-dim font-mono">
              Shared notes & prompt vault
            </span>
          </div>
        </div>

        <div className="flex items-center gap-1">
          {saveIndicator && (
            <span className="text-[10px] font-mono text-accent-success flex items-center gap-1 mr-1">
              <Check className="w-3 h-3" /> Saved
            </span>
          )}

          <button
            onClick={onClose}
            className="p-1.5 text-fg-muted hover:text-fg-primary rounded hover:bg-bg-hover transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Tabs */}
      <div className="flex items-center gap-1 px-4 py-2 border-b border-border-subtle bg-[#0a0d15] text-xs font-mono">
        <button
          onClick={() => setActiveTab('editor')}
          className={`flex items-center gap-1.5 px-3 py-1 rounded-md transition-all ${
            activeTab === 'editor'
              ? 'bg-accent-primary text-bg-base font-bold shadow-sm'
              : 'text-fg-secondary hover:text-fg-primary hover:bg-bg-hover'
          }`}
        >
          <FileEdit className="w-3 h-3" />
          <span>Editor</span>
        </button>

        <button
          onClick={() => setActiveTab('presets')}
          className={`flex items-center gap-1.5 px-3 py-1 rounded-md transition-all ${
            activeTab === 'presets'
              ? 'bg-accent-secondary text-white font-bold shadow-sm'
              : 'text-fg-secondary hover:text-fg-primary hover:bg-bg-hover'
          }`}
        >
          <Sparkles className="w-3 h-3" />
          <span>Prompt Vault</span>
          <span className="text-[9px] px-1.5 py-0.2 rounded-full bg-bg-base/30">
            {PROMPT_PRESETS.length}
          </span>
        </button>
      </div>

      {/* Body */}
      {activeTab === 'editor' ? (
        <div className="flex-1 flex flex-col min-h-0 p-3 bg-[#0a0d14]">
          <textarea
            value={content}
            onChange={(e) => setContent(e.target.value)}
            placeholder="Type notes, prompt snippets, code diffs, or instructions to share between active agent panes..."
            className="flex-1 w-full p-3 bg-[#08090f] border border-border-subtle rounded-lg text-xs font-mono text-fg-primary placeholder-fg-dim focus:outline-none focus:border-accent-primary resize-none leading-relaxed select-text"
          />

          {/* Quick Actions Bar */}
          <div className="flex items-center justify-between gap-2 pt-3">
            <div className="flex items-center gap-1">
              <button
                onClick={handleCopy}
                disabled={!content.trim()}
                className="flex items-center gap-1 px-2.5 py-1.5 rounded-md bg-[#141824] hover:bg-bg-hover border border-border-subtle text-fg-secondary hover:text-fg-primary text-xs font-mono transition-all disabled:opacity-40"
                title="Copy content to clipboard"
              >
                {copied ? <Check className="w-3 h-3 text-accent-success" /> : <Copy className="w-3 h-3" />}
                <span>{copied ? 'Copied!' : 'Copy'}</span>
              </button>

              <button
                onClick={() => {
                  if (window.confirm('Clear scratchpad content?')) {
                    setContent('');
                  }
                }}
                disabled={!content.trim()}
                className="p-1.5 rounded-md bg-[#141824] hover:bg-accent-error/20 text-fg-dim hover:text-accent-error border border-border-subtle transition-all disabled:opacity-40"
                title="Clear scratchpad"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>

            {/* Send to Active Terminal Button */}
            <button
              onClick={handleSendToActiveTerminal}
              disabled={!content.trim() || !activeSessionId}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-accent-primary hover:bg-accent-primary/90 text-bg-base text-xs font-mono font-bold transition-all shadow-sm active:scale-95 disabled:opacity-40 disabled:cursor-not-allowed"
              title={activeSessionId ? 'Inject scratchpad text into focused agent terminal' : 'No active terminal pane focused'}
            >
              <Send className="w-3 h-3" />
              <span>Send to Terminal</span>
            </button>
          </div>
        </div>
      ) : (
        /* Prompt Presets Vault */
        <div className="flex-1 overflow-y-auto p-3 space-y-2 bg-[#0a0d14]">
          <span className="text-[10px] font-mono text-fg-dim uppercase tracking-wider block px-1">
            Standard Agent Prompts
          </span>

          {PROMPT_PRESETS.map((preset) => (
            <div
              key={preset.id}
              className="p-3 rounded-lg bg-[#0e121d] border border-border-subtle hover:border-border-muted transition-all space-y-2 group"
            >
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <div className="p-1 rounded bg-[#161c2c]">{preset.icon}</div>
                  <span className="text-xs font-mono font-semibold text-fg-primary">
                    {preset.title}
                  </span>
                </div>
                <span className="text-[9px] px-1.5 py-0.2 rounded bg-bg-surface text-fg-muted font-mono">
                  {preset.category}
                </span>
              </div>

              <p className="text-[11px] font-mono text-fg-muted line-clamp-3 leading-relaxed bg-[#080a10] p-2 rounded border border-border-subtle/60 select-text">
                {preset.content}
              </p>

              <div className="flex justify-end gap-1.5 pt-1">
                <button
                  onClick={() => {
                    onSendToTerminal(preset.content);
                    onClose();
                  }}
                  disabled={!activeSessionId}
                  className="flex items-center gap-1 px-2.5 py-1 rounded bg-accent-primary/15 hover:bg-accent-primary/25 border border-accent-primary/40 text-accent-primary text-[11px] font-mono font-medium transition-all disabled:opacity-40"
                >
                  <Send className="w-3 h-3" />
                  <span>Send</span>
                </button>

                <button
                  onClick={() => handleInsertPreset(preset)}
                  className="flex items-center gap-1 px-2.5 py-1 rounded bg-[#161c2c] hover:bg-bg-hover border border-border-subtle text-fg-secondary hover:text-fg-primary text-[11px] font-mono transition-all"
                >
                  <FileEdit className="w-3 h-3" />
                  <span>Insert</span>
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </aside>
  );
};
