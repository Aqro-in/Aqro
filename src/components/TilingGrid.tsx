import React, { useRef, useState, useEffect, useCallback } from 'react';
import {
  Plus,
  Terminal,
  Sparkles,
  Columns,
  Rows,
  Layers,
  Move,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ArrowDown,
  ArrowLeftRight,
} from 'lucide-react';
import {
  LayoutNode,
  PaneState,
  SplitDirection,
  AgentType,
  SnapPosition,
  SnapTarget,
  PaneRect,
} from '../types';
import { TilingPane } from './TilingPane';
import { FloatingPane } from './FloatingPane';

interface TilingGridProps {
  layout: LayoutNode | null;
  panes: Record<string, PaneState>;
  activePaneId: string | null;
  onFocusPane: (paneId: string) => void;
  onClosePane: (paneId: string) => void;
  onSplitPane: (direction: SplitDirection) => void;
  onResizeSplit: (splitId: string, newRatio: number) => void;
  onToggleMaximize: (paneId: string) => void;
  onMovePane?: (sourcePaneId: string, targetPaneId: string, position: SnapPosition) => void;
  onToggleFloat?: (paneId: string) => void;
  onUpdateFloatingRect?: (paneId: string, rect: PaneRect) => void;
  onRestartPane?: (paneId: string) => void;
  onOpenLauncher: () => void;
  onQuickLaunch: (agent: AgentType) => void;
  onOpenSkills: () => void;
}

interface SplitNodeRendererProps {
  node: LayoutNode;
  panes: Record<string, PaneState>;
  activePaneId: string | null;
  draggedPaneId: string | null;
  onFocusPane: (paneId: string) => void;
  onClosePane: (paneId: string) => void;
  onSplitPane: (direction: SplitDirection) => void;
  onResizeSplit: (splitId: string, newRatio: number) => void;
  onToggleMaximize: (paneId: string) => void;
  onToggleFloat?: (paneId: string) => void;
  onStartDrag?: (paneId: string, e: React.PointerEvent) => void;
  onRestartPane?: (paneId: string) => void;
}

const SplitNodeRenderer: React.FC<SplitNodeRendererProps> = ({
  node,
  panes,
  activePaneId,
  draggedPaneId,
  onFocusPane,
  onClosePane,
  onSplitPane,
  onResizeSplit,
  onToggleMaximize,
  onToggleFloat,
  onStartDrag,
  onRestartPane,
}) => {
  const containerRef = useRef<HTMLDivElement>(null);

  if (node.type === 'pane') {
    const pane = panes[node.paneId];
    if (!pane || pane.isFloating) return null;
    return (
      <div className="w-full h-full p-0.5 min-w-0 min-h-0">
        <TilingPane
          pane={pane}
          isActive={activePaneId === pane.id}
          isDragged={draggedPaneId === pane.id}
          onFocus={() => onFocusPane(pane.id)}
          onClose={() => onClosePane(pane.id)}
          onSplit={onSplitPane}
          onToggleMaximize={() => onToggleMaximize(pane.id)}
          onToggleFloat={onToggleFloat ? () => onToggleFloat(pane.id) : undefined}
          onStartDrag={onStartDrag}
          onRestart={onRestartPane ? () => onRestartPane(pane.id) : undefined}
        />
      </div>
    );
  }

  const isHorizontal = node.direction === 'horizontal';

  const handleMouseDown = (e: React.MouseEvent) => {
    e.preventDefault();
    const container = containerRef.current;
    if (!container) return;

    const rect = container.getBoundingClientRect();

    const handleMouseMove = (moveEvent: MouseEvent) => {
      let ratio: number;
      if (isHorizontal) {
        ratio = (moveEvent.clientX - rect.left) / rect.width;
      } else {
        ratio = (moveEvent.clientY - rect.top) / rect.height;
      }
      onResizeSplit(node.id, ratio);
    };

    const handleMouseUp = () => {
      window.removeEventListener('mousemove', handleMouseMove);
      window.removeEventListener('mouseup', handleMouseUp);
    };

    window.addEventListener('mousemove', handleMouseMove);
    window.addEventListener('mouseup', handleMouseUp);
  };

  const firstPercent = `${(node.ratio * 100).toFixed(1)}%`;
  const secondPercent = `${((1 - node.ratio) * 100).toFixed(1)}%`;

  return (
    <div
      ref={containerRef}
      className={`w-full h-full flex ${isHorizontal ? 'flex-row' : 'flex-col'} min-w-0 min-h-0 relative`}
    >
      {/* First Child */}
      <div
        style={{ [isHorizontal ? 'width' : 'height']: firstPercent }}
        className="min-w-0 min-h-0 relative overflow-hidden"
      >
        <SplitNodeRenderer
          node={node.first}
          panes={panes}
          activePaneId={activePaneId}
          draggedPaneId={draggedPaneId}
          onFocusPane={onFocusPane}
          onClosePane={onClosePane}
          onSplitPane={onSplitPane}
          onResizeSplit={onResizeSplit}
          onToggleMaximize={onToggleMaximize}
          onToggleFloat={onToggleFloat}
          onStartDrag={onStartDrag}
          onRestartPane={onRestartPane}
        />
      </div>

      {/* Resize Handle */}
      <div
        onMouseDown={handleMouseDown}
        className={`group relative z-20 flex items-center justify-center select-none ${
          isHorizontal
            ? 'w-1.5 hover:w-1.5 cursor-col-resize -mx-0.5'
            : 'h-1.5 hover:h-1.5 cursor-row-resize -my-0.5'
        }`}
      >
        <div
          className={`transition-colors duration-100 ${
            isHorizontal ? 'w-px h-full' : 'h-px w-full'
          } bg-border-subtle group-hover:bg-accent-primary group-active:bg-accent-primary`}
        />
      </div>

      {/* Second Child */}
      <div
        style={{ [isHorizontal ? 'width' : 'height']: secondPercent }}
        className="min-w-0 min-h-0 relative overflow-hidden"
      >
        <SplitNodeRenderer
          node={node.second}
          panes={panes}
          activePaneId={activePaneId}
          draggedPaneId={draggedPaneId}
          onFocusPane={onFocusPane}
          onClosePane={onClosePane}
          onSplitPane={onSplitPane}
          onResizeSplit={onResizeSplit}
          onToggleMaximize={onToggleMaximize}
          onToggleFloat={onToggleFloat}
          onStartDrag={onStartDrag}
          onRestartPane={onRestartPane}
        />
      </div>
    </div>
  );
};

interface ActiveDragState {
  paneId: string;
  startX: number;
  startY: number;
  currentX: number;
  currentY: number;
  isDragging: boolean;
}

export const TilingGrid: React.FC<TilingGridProps> = ({
  layout,
  panes,
  activePaneId,
  onFocusPane,
  onClosePane,
  onSplitPane,
  onResizeSplit,
  onToggleMaximize,
  onMovePane,
  onToggleFloat,
  onUpdateFloatingRect,
  onRestartPane,
  onOpenLauncher,
  onQuickLaunch,
  onOpenSkills,
}) => {
  const gridContainerRef = useRef<HTMLDivElement>(null);
  const [activeDrag, setActiveDrag] = useState<ActiveDragState | null>(null);
  const [snapTarget, setSnapTarget] = useState<SnapTarget | null>(null);

  // Floating panes array
  const floatingPanes = Object.values(panes).filter((p) => p.isFloating);

  // Check if any pane is maximized
  const maximizedPaneId = Object.keys(panes).find((id) => panes[id].isMaximized);
  if (maximizedPaneId && panes[maximizedPaneId]) {
    const pane = panes[maximizedPaneId];
    return (
      <div className="w-full h-full p-1 bg-bg-base">
        <TilingPane
          pane={pane}
          isActive={true}
          onFocus={() => onFocusPane(pane.id)}
          onClose={() => onClosePane(pane.id)}
          onSplit={onSplitPane}
          onToggleMaximize={() => onToggleMaximize(pane.id)}
          onToggleFloat={onToggleFloat ? () => onToggleFloat(pane.id) : undefined}
          onRestart={onRestartPane ? () => onRestartPane(pane.id) : undefined}
        />
      </div>
    );
  }

  // Handle Drag initiation from a pane
  const handleStartDrag = useCallback(
    (paneId: string, e: React.PointerEvent) => {
      const startX = e.clientX;
      const startY = e.clientY;

      setActiveDrag({
        paneId,
        startX,
        startY,
        currentX: startX,
        currentY: startY,
        isDragging: false,
      });

      const handlePointerMove = (moveEvt: PointerEvent) => {
        const delta = Math.hypot(moveEvt.clientX - startX, moveEvt.clientY - startY);
        const isDragging = delta > 5;

        setActiveDrag({
          paneId,
          startX,
          startY,
          currentX: moveEvt.clientX,
          currentY: moveEvt.clientY,
          isDragging,
        });

        if (!isDragging || !gridContainerRef.current) {
          setSnapTarget(null);
          return;
        }

        const gridRect = gridContainerRef.current.getBoundingClientRect();
        const curX = moveEvt.clientX;
        const curY = moveEvt.clientY;

        // Check if dragging near outer perimeter of workspace grid (Workspace Snap)
        const outerMargin = 40;
        const distLeft = curX - gridRect.left;
        const distRight = gridRect.right - curX;
        const distTop = curY - gridRect.top;
        const distBottom = gridRect.bottom - curY;

        if (distLeft >= 0 && distLeft < outerMargin) {
          setSnapTarget({
            type: 'workspace',
            position: 'workspace-left',
            rect: {
              top: 0,
              left: 0,
              width: gridRect.width / 2,
              height: gridRect.height,
            },
            label: 'Snap to Workspace Left',
          });
          return;
        } else if (distRight >= 0 && distRight < outerMargin) {
          setSnapTarget({
            type: 'workspace',
            position: 'workspace-right',
            rect: {
              top: 0,
              left: gridRect.width / 2,
              width: gridRect.width / 2,
              height: gridRect.height,
            },
            label: 'Snap to Workspace Right',
          });
          return;
        } else if (distTop >= 0 && distTop < outerMargin) {
          setSnapTarget({
            type: 'workspace',
            position: 'workspace-top',
            rect: {
              top: 0,
              left: 0,
              width: gridRect.width,
              height: gridRect.height / 2,
            },
            label: 'Snap to Workspace Top',
          });
          return;
        } else if (distBottom >= 0 && distBottom < outerMargin) {
          setSnapTarget({
            type: 'workspace',
            position: 'workspace-bottom',
            rect: {
              top: gridRect.height / 2,
              left: 0,
              width: gridRect.width,
              height: gridRect.height / 2,
            },
            label: 'Snap to Workspace Bottom',
          });
          return;
        }

        // Find target pane element under pointer
        const elementsUnder = document.elementsFromPoint(curX, curY);
        const targetPaneEl = elementsUnder.find((el) => el.getAttribute('data-pane-id')) as HTMLElement | undefined;

        if (targetPaneEl) {
          const targetId = targetPaneEl.getAttribute('data-pane-id');
          if (targetId && targetId !== paneId) {
            const targetRect = targetPaneEl.getBoundingClientRect();
            const relLeft = targetRect.left - gridRect.left;
            const relTop = targetRect.top - gridRect.top;

            const px = (curX - targetRect.left) / targetRect.width;
            const py = (curY - targetRect.top) / targetRect.height;

            if (px < 0.28) {
              setSnapTarget({
                type: 'pane',
                targetPaneId: targetId,
                position: 'left',
                rect: {
                  top: relTop,
                  left: relLeft,
                  width: targetRect.width / 2,
                  height: targetRect.height,
                },
                label: 'Snap Left',
              });
            } else if (px > 0.72) {
              setSnapTarget({
                type: 'pane',
                targetPaneId: targetId,
                position: 'right',
                rect: {
                  top: relTop,
                  left: relLeft + targetRect.width / 2,
                  width: targetRect.width / 2,
                  height: targetRect.height,
                },
                label: 'Snap Right',
              });
            } else if (py < 0.28) {
              setSnapTarget({
                type: 'pane',
                targetPaneId: targetId,
                position: 'top',
                rect: {
                  top: relTop,
                  left: relLeft,
                  width: targetRect.width,
                  height: targetRect.height / 2,
                },
                label: 'Snap Top',
              });
            } else if (py > 0.72) {
              setSnapTarget({
                type: 'pane',
                targetPaneId: targetId,
                position: 'bottom',
                rect: {
                  top: relTop + targetRect.height / 2,
                  left: relLeft,
                  width: targetRect.width,
                  height: targetRect.height / 2,
                },
                label: 'Snap Bottom',
              });
            } else {
              setSnapTarget({
                type: 'pane',
                targetPaneId: targetId,
                position: 'swap',
                rect: {
                  top: relTop,
                  left: relLeft,
                  width: targetRect.width,
                  height: targetRect.height,
                },
                label: 'Swap Window Positions',
              });
            }
            return;
          }
        }

        setSnapTarget(null);
      };

      const handlePointerUp = () => {
        window.removeEventListener('pointermove', handlePointerMove);
        window.removeEventListener('pointerup', handlePointerUp);

        // Apply drop / snap if valid
        setActiveDrag((prev) => {
          if (prev?.isDragging) {
            setSnapTarget((currentSnap) => {
              if (currentSnap && onMovePane) {
                if (currentSnap.type === 'workspace') {
                  onMovePane(prev.paneId, '', currentSnap.position);
                } else if (currentSnap.targetPaneId) {
                  onMovePane(prev.paneId, currentSnap.targetPaneId, currentSnap.position);
                }
              }
              return null;
            });
          }
          return null;
        });
      };

      window.addEventListener('pointermove', handlePointerMove);
      window.addEventListener('pointerup', handlePointerUp);
    },
    [onMovePane]
  );

  const draggedPane = activeDrag?.paneId ? panes[activeDrag.paneId] : null;

  // If no tiled panes in workspace (and no floating panes), show sleek Launchpad
  if ((!layout || Object.keys(panes).length === 0) && floatingPanes.length === 0) {
    return (
      <div className="w-full h-full flex flex-col items-center justify-center p-6 bg-bg-base select-none">
        <div className="max-w-lg w-full flex flex-col items-center text-center">
          <div className="w-10 h-10 rounded-lg bg-bg-card border border-border-muted flex items-center justify-center text-accent-primary mb-4 shadow-sm">
            <Terminal className="w-5 h-5" />
          </div>

          <h2 className="text-base font-semibold text-fg-primary mb-1 tracking-tight">
            No Active Sessions
          </h2>
          <p className="text-fg-muted text-xs mb-6 max-w-sm">
            Launch an agent CLI session or split panes to start pair-programming.
          </p>

          {/* Quick Launch Cards */}
          <div className="grid grid-cols-2 gap-2 w-full mb-4">
            <button
              onClick={() => onQuickLaunch('agy')}
              className="flex items-start gap-2.5 p-3 rounded-lg bg-bg-card border border-border-subtle hover:border-accent-primary/40 hover:bg-bg-hover text-left transition-all group"
            >
              <div className="p-1.5 rounded bg-accent-primary/10 text-accent-primary border border-accent-primary/20">
                <Sparkles className="w-3.5 h-3.5" />
              </div>
              <div className="min-w-0">
                <div className="text-xs font-semibold text-fg-primary font-mono flex items-center gap-1">
                  Antigravity
                  <span className="text-[9px] text-accent-primary">agy</span>
                </div>
                <div className="text-[11px] text-fg-muted truncate">Google Pair-Programmer</div>
              </div>
            </button>

            <button
              onClick={() => onQuickLaunch('claude')}
              className="flex items-start gap-2.5 p-3 rounded-lg bg-bg-card border border-border-subtle hover:border-accent-amber/40 hover:bg-bg-hover text-left transition-all group"
            >
              <div className="p-1.5 rounded bg-accent-amber/10 text-accent-amber border border-accent-amber/20">
                <Terminal className="w-3.5 h-3.5" />
              </div>
              <div className="min-w-0">
                <div className="text-xs font-semibold text-fg-primary font-mono flex items-center gap-1">
                  Claude Code
                  <span className="text-[9px] text-accent-amber">claude</span>
                </div>
                <div className="text-[11px] text-fg-muted truncate">Anthropic Coding CLI</div>
              </div>
            </button>

            <button
              onClick={() => onQuickLaunch('opencode')}
              className="flex items-start gap-2.5 p-3 rounded-lg bg-bg-card border border-border-subtle hover:border-accent-secondary/40 hover:bg-bg-hover text-left transition-all group"
            >
              <div className="p-1.5 rounded bg-accent-secondary/10 text-accent-secondary border border-accent-secondary/20">
                <Terminal className="w-3.5 h-3.5" />
              </div>
              <div className="min-w-0">
                <div className="text-xs font-semibold text-fg-primary font-mono flex items-center gap-1">
                  OpenCode
                  <span className="text-[9px] text-accent-secondary">opencode</span>
                </div>
                <div className="text-[11px] text-fg-muted truncate">Open-Source Assistant</div>
              </div>
            </button>

            <button
              onClick={() => onQuickLaunch('hermes')}
              className="flex items-start gap-2.5 p-3 rounded-lg bg-bg-card border border-border-subtle hover:border-accent-success/40 hover:bg-bg-hover text-left transition-all group"
            >
              <div className="p-1.5 rounded bg-accent-success/10 text-accent-success border border-accent-success/20">
                <Terminal className="w-3.5 h-3.5" />
              </div>
              <div className="min-w-0">
                <div className="text-xs font-semibold text-fg-primary font-mono flex items-center gap-1">
                  Hermes
                  <span className="text-[9px] text-accent-success">hermes</span>
                </div>
                <div className="text-[11px] text-fg-muted truncate">Autonomous Agent</div>
              </div>
            </button>
          </div>

          {/* Quick Custom Session & Cheat Sheet */}
          <div className="flex items-center gap-2 text-xs">
            <button
              onClick={() => onOpenLauncher()}
              className="flex items-center gap-1 px-3 py-1.5 rounded-md bg-accent-primary/15 hover:bg-accent-primary/25 border border-accent-primary/30 text-accent-primary text-xs font-mono font-medium transition-all"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>Custom Session... (Alt+N)</span>
            </button>

            <button
              onClick={() => onQuickLaunch('custom')}
              className="flex items-center gap-1 px-3 py-1.5 rounded-md bg-bg-card hover:bg-bg-hover border border-border-subtle text-fg-secondary hover:text-fg-primary text-xs font-mono transition-all"
            >
              <Terminal className="w-3.5 h-3.5" />
              <span>Default Shell</span>
            </button>
          </div>
        </div>
      </div>
    );
  }

  // Get Icon for snap target
  const getSnapIcon = (pos: SnapPosition) => {
    switch (pos) {
      case 'left':
      case 'workspace-left':
        return <ArrowLeft className="w-4 h-4 text-accent-primary" />;
      case 'right':
      case 'workspace-right':
        return <ArrowRight className="w-4 h-4 text-accent-primary" />;
      case 'top':
      case 'workspace-top':
        return <ArrowUp className="w-4 h-4 text-accent-primary" />;
      case 'bottom':
      case 'workspace-bottom':
        return <ArrowDown className="w-4 h-4 text-accent-primary" />;
      case 'swap':
        return <ArrowLeftRight className="w-4 h-4 text-accent-amber" />;
    }
  };

  return (
    <div
      ref={gridContainerRef}
      className="w-full h-full p-0.5 bg-bg-base overflow-hidden relative select-none"
    >
      {/* Tiling Split Layout Renderer */}
      {layout && (
        <SplitNodeRenderer
          node={layout}
          panes={panes}
          activePaneId={activePaneId}
          draggedPaneId={activeDrag?.isDragging ? activeDrag.paneId : null}
          onFocusPane={onFocusPane}
          onClosePane={onClosePane}
          onSplitPane={onSplitPane}
          onResizeSplit={onResizeSplit}
          onToggleMaximize={onToggleMaximize}
          onToggleFloat={onToggleFloat}
          onStartDrag={handleStartDrag}
          onRestartPane={onRestartPane}
        />
      )}

      {/* Floating Panes Layer */}
      {floatingPanes.map((pane) => (
        <FloatingPane
          key={pane.id}
          pane={pane}
          isActive={activePaneId === pane.id}
          onFocus={() => onFocusPane(pane.id)}
          onClose={() => onClosePane(pane.id)}
          onDock={() => onToggleFloat && onToggleFloat(pane.id)}
          onToggleMaximize={() => onToggleMaximize(pane.id)}
          onUpdateRect={(r) => onUpdateFloatingRect && onUpdateFloatingRect(pane.id, r)}
          onStartDragForTilingSnap={(e) => handleStartDrag(pane.id, e)}
          onRestart={onRestartPane ? () => onRestartPane(pane.id) : undefined}
        />
      ))}

      {/* Snapping Preview Indicator Overlay */}
      {activeDrag?.isDragging && snapTarget && (
        <div
          style={{
            top: `${snapTarget.rect.top}px`,
            left: `${snapTarget.rect.left}px`,
            width: `${snapTarget.rect.width}px`,
            height: `${snapTarget.rect.height}px`,
          }}
          className="pointer-events-none absolute z-40 rounded-lg border-2 border-accent-primary bg-gradient-to-br from-accent-primary/20 to-accent-primary/5 backdrop-blur-[2px] shadow-[0_0_30px_rgba(212,175,55,0.3)] transition-all duration-100 ease-out flex items-center justify-center animate-pulse"
        >
          <div className="flex items-center gap-2 px-3 py-1.5 rounded-md bg-[#0a0d14]/90 border border-accent-primary/50 text-accent-primary text-xs font-mono font-bold shadow-xl">
            {getSnapIcon(snapTarget.position)}
            <span>{snapTarget.label}</span>
          </div>
        </div>
      )}

      {/* Dragging Floating Ghost Card */}
      {activeDrag?.isDragging && draggedPane && (
        <div
          style={{
            transform: `translate3d(${activeDrag.currentX + 16}px, ${activeDrag.currentY + 16}px, 0)`,
          }}
          className="fixed top-0 left-0 pointer-events-none z-50 flex items-center gap-2 px-3 py-2 rounded-lg bg-[#0c0f18]/95 border border-accent-primary/60 text-fg-primary text-xs font-mono shadow-[0_12px_30px_rgba(0,0,0,0.8)] backdrop-blur-md rotate-2 transition-transform"
        >
          <Move className="w-3.5 h-3.5 text-accent-primary animate-bounce" />
          <span className="font-bold text-accent-primary uppercase">{draggedPane.agent}</span>
          <span className="text-fg-muted truncate max-w-[150px]">
            {draggedPane.cwd ? draggedPane.cwd.split(/[\\/]/).filter(Boolean).pop() : 'session'}
          </span>
        </div>
      )}
    </div>
  );
};

