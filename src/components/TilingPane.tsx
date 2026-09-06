import React from 'react';
import {
  Columns,
  Rows,
  Maximize2,
  Minimize2,
  X,
  Terminal as TermIcon,
  ShieldCheck,
  GripVertical,
  Layers,
} from 'lucide-react';
import { PaneState, SplitDirection } from '../types';
import { TerminalPane } from './TerminalPane';

interface TilingPaneProps {
  pane: PaneState;
  isActive: boolean;
  isDragged?: boolean;
  onFocus: () => void;
  onClose: () => void;
  onSplit: (direction: SplitDirection) => void;
  onToggleMaximize: () => void;
  onToggleFloat?: () => void;
  onStartDrag?: (paneId: string, e: React.PointerEvent) => void;
  onRestart?: () => void;
}

const AGENT_META: Record<string, { label: string; badgeClass: string }> = {
  agy: {
    label: 'AGY',
    badgeClass: 'bg-accent-primary/10 text-accent-primary border-accent-primary/30',
  },
  claude: {
    label: 'CLAUDE',
    badgeClass: 'bg-accent-amber/10 text-accent-amber border-accent-amber/30',
  },
  opencode: {
    label: 'OPENCODE',
    badgeClass: 'bg-accent-secondary/10 text-accent-secondary border-accent-secondary/30',
  },
  hermes: {
    label: 'HERMES',
    badgeClass: 'bg-accent-success/10 text-accent-success border-accent-success/30',
  },
  custom: {
    label: 'SHELL',
    badgeClass: 'bg-fg-dim/20 text-fg-secondary border-border-muted',
  },
};

export const TilingPane: React.FC<TilingPaneProps> = ({
  pane,
  isActive,
  isDragged = false,
  onFocus,
  onClose,
  onSplit,
  onToggleMaximize,
  onToggleFloat,
  onStartDrag,
  onRestart,
}) => {
  const meta = AGENT_META[pane.agent] || AGENT_META.custom;

  // Format short cwd
  const formattedCwd = pane.cwd
    ? pane.cwd.split(/[\\/]/).filter(Boolean).slice(-2).join('/')
    : '~';

  const handleHeaderPointerDown = (e: React.PointerEvent) => {
    // If left click and not on a button, trigger drag
    if (e.button === 0 && onStartDrag) {
      const target = e.target as HTMLElement;
      if (!target.closest('button')) {
        onStartDrag(pane.id, e);
      }
    }
  };

  return (
    <div
      data-pane-id={pane.id}
      onClick={onFocus}
      className={`group/pane relative flex flex-col w-full h-full rounded-md overflow-hidden bg-[#0a0c12] transition-all duration-100 ${
        isDragged ? 'opacity-40 border-2 border-dashed border-accent-primary/60 scale-[0.99]' : ''
      } ${
        isActive
          ? 'shadow-pane-active ring-1 ring-accent-primary/60 z-10'
          : 'shadow-pane-inactive opacity-95 hover:opacity-100 border border-border-subtle'
      }`}
    >
      {/* Sleek Pane Header Bar with Drag Handle */}
      <div
        onPointerDown={handleHeaderPointerDown}
        className={`flex items-center justify-between px-2 h-7 select-none border-b transition-colors cursor-grab active:cursor-grabbing ${
          isActive
            ? 'bg-bg-surface border-accent-primary/30 text-fg-primary'
            : 'bg-bg-base border-border-subtle text-fg-muted'
        }`}
      >
        {/* Left: Move Grip, Agent Type & Active Profile */}
        <div className="flex items-center gap-1.5 min-w-0 pointer-events-none">
          <GripVertical className="w-3 h-3 text-fg-dim group-hover/pane:text-accent-primary transition-colors" />

          <div
            className={`flex items-center gap-1 px-1.5 py-0.2 rounded text-[9px] font-mono font-bold tracking-wider border ${meta.badgeClass}`}
          >
            <TermIcon className="w-2.5 h-2.5" />
            <span>{meta.label}</span>
          </div>

          {pane.profileAlias && (
            <div className="flex items-center gap-0.5 px-1.5 py-0.2 rounded text-[9px] font-mono bg-accent-secondary/10 text-accent-secondary border border-accent-secondary/30">
              <ShieldCheck className="w-2.5 h-2.5" />
              <span>{pane.profileAlias}</span>
            </div>
          )}

          <span className="text-[11px] text-fg-muted font-mono truncate max-w-[160px]" title={pane.cwd}>
            {formattedCwd}
          </span>
        </div>

        {/* Right: Quick Pane Controls */}
        <div className="flex items-center gap-0.5 opacity-60 group-hover/pane:opacity-100 transition-opacity">
          {/* Split Horizontal */}
          <button
            onClick={(e) => {
              e.stopPropagation();
              onSplit('horizontal');
            }}
            title="Split Right (Alt+Shift+H)"
            className="p-1 hover:bg-bg-card hover:text-accent-primary rounded text-fg-dim transition-colors"
          >
            <Columns className="w-3 h-3" />
          </button>

          {/* Split Vertical */}
          <button
            onClick={(e) => {
              e.stopPropagation();
              onSplit('vertical');
            }}
            title="Split Down (Alt+Shift+V)"
            className="p-1 hover:bg-bg-card hover:text-accent-primary rounded text-fg-dim transition-colors"
          >
            <Rows className="w-3 h-3" />
          </button>

          {/* Floating Mode Toggle */}
          {onToggleFloat && (
            <button
              onClick={(e) => {
                e.stopPropagation();
                onToggleFloat();
              }}
              title="Float Window (Alt+F)"
              className="p-1 hover:bg-bg-card hover:text-accent-secondary rounded text-fg-dim transition-colors"
            >
              <Layers className="w-3 h-3" />
            </button>
          )}

          {/* Maximize / Restore */}
          <button
            onClick={(e) => {
              e.stopPropagation();
              onToggleMaximize();
            }}
            title={pane.isMaximized ? 'Restore Size (Alt+M)' : 'Maximize Pane (Alt+M)'}
            className="p-1 hover:bg-bg-card hover:text-accent-primary rounded text-fg-dim transition-colors"
          >
            {pane.isMaximized ? (
              <Minimize2 className="w-3 h-3 text-accent-primary" />
            ) : (
              <Maximize2 className="w-3 h-3" />
            )}
          </button>

          {/* Close */}
          <button
            onClick={(e) => {
              e.stopPropagation();
              onClose();
            }}
            title="Close Pane (Alt+W)"
            className="p-1 hover:bg-accent-error/20 hover:text-accent-error rounded text-fg-dim transition-colors ml-0.5"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      </div>

      {/* Terminal Viewport */}
      <div className="flex-1 w-full h-full bg-[#090b10] relative">
        <TerminalPane
          sessionId={pane.sessionId}
          isActive={isActive}
          onFocus={onFocus}
          onRestart={onRestart}
        />
      </div>
    </div>
  );
};

