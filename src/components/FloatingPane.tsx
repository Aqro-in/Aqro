import React, { useRef, useState, useEffect, useCallback } from 'react';
import {
  GripHorizontal,
  Layout,
  Maximize2,
  Minimize2,
  X,
  Terminal as TermIcon,
  ShieldCheck,
  Move,
} from 'lucide-react';
import { PaneState, PaneRect } from '../types';
import { TerminalPane } from './TerminalPane';

interface FloatingPaneProps {
  pane: PaneState;
  isActive: boolean;
  onFocus: () => void;
  onClose: () => void;
  onDock: () => void;
  onToggleMaximize: () => void;
  onUpdateRect: (rect: PaneRect) => void;
  onStartDragForTilingSnap?: (e: React.PointerEvent) => void;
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

const SNAP_THRESHOLD = 24;
const MIN_WIDTH = 340;
const MIN_HEIGHT = 220;

export const FloatingPane: React.FC<FloatingPaneProps> = ({
  pane,
  isActive,
  onFocus,
  onClose,
  onDock,
  onToggleMaximize,
  onUpdateRect,
  onStartDragForTilingSnap,
  onRestart,
}) => {
  const meta = AGENT_META[pane.agent] || AGENT_META.custom;
  const containerRef = useRef<HTMLDivElement>(null);

  const rect: PaneRect = pane.floatingRect || {
    x: 100,
    y: 80,
    width: 600,
    height: 400,
  };

  const [isDragging, setIsDragging] = useState(false);
  const [isResizing, setIsResizing] = useState(false);
  const [resizeDirection, setResizeDirection] = useState<string | null>(null);

  // Dragging logic with magnetic edge snapping
  const handleHeaderPointerDown = (e: React.PointerEvent) => {
    // Only left click
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (target.closest('button')) return;

    onFocus();

    const startPointerX = e.clientX;
    const startPointerY = e.clientY;
    const startX = rect.x;
    const startY = rect.y;

    let hasMoved = false;

    const handlePointerMove = (moveEvt: PointerEvent) => {
      const deltaX = moveEvt.clientX - startPointerX;
      const deltaY = moveEvt.clientY - startPointerY;

      if (!hasMoved && (Math.abs(deltaX) > 4 || Math.abs(deltaY) > 4)) {
        hasMoved = true;
        setIsDragging(true);
      }

      if (!hasMoved) return;

      // Get parent container bounds
      const parent = containerRef.current?.parentElement;
      const parentRect = parent ? parent.getBoundingClientRect() : { width: window.innerWidth, height: window.innerHeight };

      let nextX = startX + deltaX;
      let nextY = startY + deltaY;

      // Magnetic Snapping to Left/Right/Top/Bottom screen edges
      if (Math.abs(nextX) < SNAP_THRESHOLD) {
        nextX = 4;
      } else if (Math.abs(nextX + rect.width - parentRect.width) < SNAP_THRESHOLD) {
        nextX = parentRect.width - rect.width - 4;
      }

      if (Math.abs(nextY) < SNAP_THRESHOLD) {
        nextY = 4;
      } else if (Math.abs(nextY + rect.height - parentRect.height) < SNAP_THRESHOLD) {
        nextY = parentRect.height - rect.height - 4;
      }

      onUpdateRect({
        ...rect,
        x: Math.max(0, nextX),
        y: Math.max(0, nextY),
      });
    };

    const handlePointerUp = () => {
      setIsDragging(false);
      window.removeEventListener('pointermove', handlePointerMove);
      window.removeEventListener('pointerup', handlePointerUp);
    };

    window.addEventListener('pointermove', handlePointerMove);
    window.addEventListener('pointerup', handlePointerUp);
  };

  // 8-Direction Resizing logic
  const handleResizePointerDown = (dir: string, e: React.PointerEvent) => {
    e.preventDefault();
    e.stopPropagation();
    onFocus();

    setIsResizing(true);
    setResizeDirection(dir);

    const startPointerX = e.clientX;
    const startPointerY = e.clientY;
    const initialRect = { ...rect };

    const handlePointerMove = (moveEvt: PointerEvent) => {
      const deltaX = moveEvt.clientX - startPointerX;
      const deltaY = moveEvt.clientY - startPointerY;

      let newX = initialRect.x;
      let newY = initialRect.y;
      let newWidth = initialRect.width;
      let newHeight = initialRect.height;

      if (dir.includes('e')) {
        newWidth = Math.max(MIN_WIDTH, initialRect.width + deltaX);
      }
      if (dir.includes('s')) {
        newHeight = Math.max(MIN_HEIGHT, initialRect.height + deltaY);
      }
      if (dir.includes('w')) {
        const potentialWidth = initialRect.width - deltaX;
        if (potentialWidth >= MIN_WIDTH) {
          newWidth = potentialWidth;
          newX = initialRect.x + deltaX;
        }
      }
      if (dir.includes('n')) {
        const potentialHeight = initialRect.height - deltaY;
        if (potentialHeight >= MIN_HEIGHT) {
          newHeight = potentialHeight;
          newY = initialRect.y + deltaY;
        }
      }

      onUpdateRect({
        x: newX,
        y: newY,
        width: newWidth,
        height: newHeight,
      });
    };

    const handlePointerUp = () => {
      setIsResizing(false);
      setResizeDirection(null);
      window.removeEventListener('pointermove', handlePointerMove);
      window.removeEventListener('pointerup', handlePointerUp);
    };

    window.addEventListener('pointermove', handlePointerMove);
    window.addEventListener('pointerup', handlePointerUp);
  };

  const formattedCwd = pane.cwd
    ? pane.cwd.split(/[\\/]/).filter(Boolean).slice(-2).join('/')
    : '~';

  return (
    <div
      ref={containerRef}
      data-pane-id={pane.id}
      onClick={onFocus}
      style={{
        transform: `translate3d(${rect.x}px, ${rect.y}px, 0)`,
        width: `${rect.width}px`,
        height: `${rect.height}px`,
        zIndex: pane.zIndex || 100,
      }}
      className={`absolute top-0 left-0 flex flex-col rounded-lg overflow-hidden shadow-2xl transition-shadow select-none ${
        isActive
          ? 'ring-2 ring-accent-primary shadow-[0_12px_40px_rgba(212,175,55,0.18)] bg-[#0c0e16]'
          : 'ring-1 ring-border-muted shadow-[0_8px_30px_rgba(0,0,0,0.6)] opacity-95 bg-[#090b12]'
      }`}
    >
      {/* Floating Window Title Bar */}
      <div
        onPointerDown={handleHeaderPointerDown}
        className={`flex items-center justify-between px-3 h-8 cursor-grab active:cursor-grabbing border-b transition-colors ${
          isActive
            ? 'bg-bg-surface border-accent-primary/40 text-fg-primary'
            : 'bg-bg-card border-border-subtle text-fg-muted'
        }`}
      >
        {/* Left: Move Grip, Agent Badge, Profile, Path */}
        <div className="flex items-center gap-2 min-w-0 pointer-events-none">
          <GripHorizontal className="w-3.5 h-3.5 text-accent-primary opacity-80" />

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

          <span
            className="text-[11px] text-fg-muted font-mono truncate max-w-[200px]"
            title={pane.cwd}
          >
            {formattedCwd}
          </span>
        </div>

        {/* Right: Window Controls (Dock, Maximize, Close) */}
        <div className="flex items-center gap-1">
          {/* Dock back into Tiling Grid button */}
          <button
            onClick={(e) => {
              e.stopPropagation();
              onDock();
            }}
            title="Snap / Dock back into Tiling Layout (Alt+F)"
            className="p-1 hover:bg-accent-primary/15 hover:text-accent-primary rounded text-fg-dim transition-colors"
          >
            <Layout className="w-3 h-3" />
          </button>

          <button
            onClick={(e) => {
              e.stopPropagation();
              onToggleMaximize();
            }}
            title={pane.isMaximized ? 'Restore Window (Alt+M)' : 'Maximize Window (Alt+M)'}
            className="p-1 hover:bg-bg-hover hover:text-accent-primary rounded text-fg-dim transition-colors"
          >
            {pane.isMaximized ? (
              <Minimize2 className="w-3 h-3 text-accent-primary" />
            ) : (
              <Maximize2 className="w-3 h-3" />
            )}
          </button>

          <button
            onClick={(e) => {
              e.stopPropagation();
              onClose();
            }}
            title="Close Window (Alt+W)"
            className="p-1 hover:bg-accent-error/20 hover:text-accent-error rounded text-fg-dim transition-colors ml-0.5"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      </div>

      {/* Terminal Viewport */}
      <div className="flex-1 w-full h-full bg-[#0a0d14] relative overflow-hidden">
        <TerminalPane
          sessionId={pane.sessionId}
          isActive={isActive}
          onFocus={onFocus}
          onRestart={onRestart}
        />
      </div>

      {/* 8 Resizing Handles */}
      {/* Edges */}
      <div
        onPointerDown={(e) => handleResizePointerDown('n', e)}
        className="absolute top-0 left-2 right-2 h-1.5 cursor-ns-resize z-30"
      />
      <div
        onPointerDown={(e) => handleResizePointerDown('s', e)}
        className="absolute bottom-0 left-2 right-2 h-1.5 cursor-ns-resize z-30"
      />
      <div
        onPointerDown={(e) => handleResizePointerDown('w', e)}
        className="absolute top-2 bottom-2 left-0 w-1.5 cursor-ew-resize z-30"
      />
      <div
        onPointerDown={(e) => handleResizePointerDown('e', e)}
        className="absolute top-2 bottom-2 right-0 w-1.5 cursor-ew-resize z-30"
      />

      {/* Corners */}
      <div
        onPointerDown={(e) => handleResizePointerDown('nw', e)}
        className="absolute top-0 left-0 w-3 h-3 cursor-nwse-resize z-40"
      />
      <div
        onPointerDown={(e) => handleResizePointerDown('ne', e)}
        className="absolute top-0 right-0 w-3 h-3 cursor-nesw-resize z-40"
      />
      <div
        onPointerDown={(e) => handleResizePointerDown('sw', e)}
        className="absolute bottom-0 left-0 w-3 h-3 cursor-nesw-resize z-40"
      />
      <div
        onPointerDown={(e) => handleResizePointerDown('se', e)}
        className="absolute bottom-0 right-0 w-3 h-3 cursor-nwse-resize z-40"
      />
    </div>
  );
};
