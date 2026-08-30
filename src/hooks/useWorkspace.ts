import { useState, useCallback, useEffect } from 'react';
import { Workspace, LayoutNode, LayoutNodePane, PaneState, SplitDirection, AgentType, SnapPosition, PaneRect } from '../types';
import { spawnSession, killSession } from '../services/api';
import { wsClient } from '../services/websocket';

function createInitialWorkspace(): Workspace {
  return {
    id: 'ws-1',
    name: '1: Main',
    layout: null,
    panes: {},
    activePaneId: null,
  };
}

function findAndReplaceNode(
  root: LayoutNode | null,
  targetId: string,
  replaceFn: (node: LayoutNode) => LayoutNode | null
): LayoutNode | null {
  if (!root) return null;

  if (root.id === targetId || (root.type === 'pane' && root.paneId === targetId)) {
    return replaceFn(root);
  }

  if (root.type === 'split') {
    const newFirst = findAndReplaceNode(root.first, targetId, replaceFn);
    const newSecond = findAndReplaceNode(root.second, targetId, replaceFn);

    if (!newFirst && newSecond) return newSecond;
    if (!newSecond && newFirst) return newFirst;
    if (!newFirst && !newSecond) return null;

    return {
      ...root,
      first: newFirst!,
      second: newSecond!,
    };
  }

  return root;
}

function removePaneFromLayout(root: LayoutNode | null, paneId: string): LayoutNode | null {
  if (!root) return null;
  if (root.type === 'pane') {
    return root.paneId === paneId ? null : root;
  }
  if (root.type === 'split') {
    const newFirst = removePaneFromLayout(root.first, paneId);
    const newSecond = removePaneFromLayout(root.second, paneId);

    if (!newFirst && newSecond) return newSecond;
    if (!newSecond && newFirst) return newFirst;
    if (!newFirst && !newSecond) return null;

    return {
      ...root,
      first: newFirst!,
      second: newSecond!,
    };
  }
  return root;
}

function swapPanesInLayout(root: LayoutNode | null, paneId1: string, paneId2: string): LayoutNode | null {
  if (!root || paneId1 === paneId2) return root;
  if (root.type === 'pane') {
    if (root.paneId === paneId1) return { ...root, paneId: paneId2 };
    if (root.paneId === paneId2) return { ...root, paneId: paneId1 };
    return root;
  }
  if (root.type === 'split') {
    return {
      ...root,
      first: swapPanesInLayout(root.first, paneId1, paneId2)!,
      second: swapPanesInLayout(root.second, paneId1, paneId2)!,
    };
  }
  return root;
}

function insertPaneRelative(
  root: LayoutNode | null,
  targetPaneId: string,
  sourcePaneId: string,
  position: 'left' | 'right' | 'top' | 'bottom'
): LayoutNode | null {
  const sourceNode: LayoutNodePane = {
    type: 'pane',
    id: `node-${Date.now()}-${Math.random().toString(36).substring(2, 6)}`,
    paneId: sourcePaneId,
  };

  if (!root) return sourceNode;

  if (root.type === 'pane') {
    if (root.paneId === targetPaneId) {
      const splitId = `split-${Date.now()}-${Math.random().toString(36).substring(2, 6)}`;
      if (position === 'left') {
        return {
          type: 'split',
          id: splitId,
          direction: 'horizontal',
          ratio: 0.5,
          first: sourceNode,
          second: root,
        };
      } else if (position === 'right') {
        return {
          type: 'split',
          id: splitId,
          direction: 'horizontal',
          ratio: 0.5,
          first: root,
          second: sourceNode,
        };
      } else if (position === 'top') {
        return {
          type: 'split',
          id: splitId,
          direction: 'vertical',
          ratio: 0.5,
          first: sourceNode,
          second: root,
        };
      } else {
        return {
          type: 'split',
          id: splitId,
          direction: 'vertical',
          ratio: 0.5,
          first: root,
          second: sourceNode,
        };
      }
    }
    return root;
  }

  if (root.type === 'split') {
    return {
      ...root,
      first: insertPaneRelative(root.first, targetPaneId, sourcePaneId, position)!,
      second: insertPaneRelative(root.second, targetPaneId, sourcePaneId, position)!,
    };
  }

  return root;
}

function equalizeTreeSplits(root: LayoutNode | null): LayoutNode | null {
  if (!root) return null;
  if (root.type === 'pane') return root;
  return {
    ...root,
    ratio: 0.5,
    first: equalizeTreeSplits(root.first)!,
    second: equalizeTreeSplits(root.second)!,
  };
}

function rotateTreeDirections(root: LayoutNode | null): LayoutNode | null {
  if (!root) return null;
  if (root.type === 'pane') return root;
  return {
    ...root,
    direction: root.direction === 'horizontal' ? 'vertical' : 'horizontal',
    first: rotateTreeDirections(root.first)!,
    second: rotateTreeDirections(root.second)!,
  };
}

function collectAllPaneIds(root: LayoutNode | null): string[] {
  if (!root) return [];
  if (root.type === 'pane') return [root.paneId];
  return [...collectAllPaneIds(root.first), ...collectAllPaneIds(root.second)];
}

export function useWorkspace() {
  const [workspaces, setWorkspaces] = useState<Workspace[]>([createInitialWorkspace()]);
  const [activeWorkspaceId, setActiveWorkspaceId] = useState<string>('ws-1');

  const activeWorkspace = workspaces.find((w) => w.id === activeWorkspaceId) || workspaces[0];

  // Keep WebSocket informed about active pane's cwd for Git watching
  useEffect(() => {
    if (activeWorkspace.activePaneId && activeWorkspace.panes[activeWorkspace.activePaneId]) {
      const pane = activeWorkspace.panes[activeWorkspace.activePaneId];
      if (pane.cwd) {
        wsClient.watchCwd(pane.cwd);
      }
    }
  }, [activeWorkspace.activePaneId, activeWorkspace.panes]);

  const updateActiveWorkspace = useCallback(
    (updater: (ws: Workspace) => Workspace) => {
      setWorkspaces((prev) =>
        prev.map((w) => (w.id === activeWorkspaceId ? updater(w) : w))
      );
    },
    [activeWorkspaceId]
  );

  const spawnNewPane = useCallback(
    async (params: {
      agent: AgentType;
      profileId?: string;
      cwd?: string;
      args?: string[];
      splitDirection?: SplitDirection;
      targetPaneId?: string;
    }) => {
      try {
        const session = await spawnSession({
          agent: params.agent,
          profileId: params.profileId,
          cwd: params.cwd,
          args: params.args,
        });

        const newPaneId = `pane-${Date.now()}`;
        const newPaneState: PaneState = {
          id: newPaneId,
          sessionId: session.id,
          agent: params.agent,
          title: session.title,
          profileId: params.profileId,
          profileAlias: session.profileAlias,
          cwd: session.cwd,
          args: session.args,
          status: 'running',
        };

        updateActiveWorkspace((ws) => {
          const newPanes = { ...ws.panes, [newPaneId]: newPaneState };
          const newPaneNode: LayoutNode = {
            type: 'pane',
            id: `node-${Date.now()}`,
            paneId: newPaneId,
          };

          if (!ws.layout) {
            return {
              ...ws,
              layout: newPaneNode,
              panes: newPanes,
              activePaneId: newPaneId,
            };
          }

          const targetId = params.targetPaneId || ws.activePaneId;
          const direction = params.splitDirection || 'horizontal';

          let updatedLayout: LayoutNode | null = null;
          if (targetId && ws.panes[targetId] && !ws.panes[targetId].isFloating) {
            updatedLayout = findAndReplaceNode(ws.layout, targetId, (oldNode) => ({
              type: 'split',
              id: `split-${Date.now()}`,
              direction,
              ratio: 0.5,
              first: oldNode,
              second: newPaneNode,
            }));
          } else {
            updatedLayout = {
              type: 'split',
              id: `split-${Date.now()}`,
              direction: 'horizontal',
              ratio: 0.5,
              first: ws.layout,
              second: newPaneNode,
            };
          }

          return {
            ...ws,
            layout: updatedLayout,
            panes: newPanes,
            activePaneId: newPaneId,
          };
        });

        return newPaneState;
      } catch (err: any) {
        console.error('Failed to spawn new pane session:', err);
        throw err;
      }
    },
    [updateActiveWorkspace]
  );

  const closePane = useCallback(
    async (paneId: string) => {
      const pane = activeWorkspace.panes[paneId];
      if (pane) {
        try {
          await killSession(pane.sessionId);
        } catch (e) {
          console.warn('Error killing session:', e);
        }
      }

      updateActiveWorkspace((ws) => {
        const remainingPanes = { ...ws.panes };
        delete remainingPanes[paneId];

        const newLayout = removePaneFromLayout(ws.layout, paneId);
        const allIds = collectAllPaneIds(newLayout);
        const remainingKeys = Object.keys(remainingPanes);
        const nextActiveId = allIds.length > 0 ? allIds[0] : (remainingKeys.length > 0 ? remainingKeys[0] : null);

        return {
          ...ws,
          layout: newLayout,
          panes: remainingPanes,
          activePaneId: ws.activePaneId === paneId ? nextActiveId : ws.activePaneId,
        };
      });
    },
    [activeWorkspace.panes, updateActiveWorkspace]
  );

  const splitActivePane = useCallback(
    (direction: SplitDirection) => {
      const activePane = activeWorkspace.activePaneId
        ? activeWorkspace.panes[activeWorkspace.activePaneId]
        : null;

      spawnNewPane({
        agent: activePane?.agent || 'agy',
        profileId: activePane?.profileId,
        cwd: activePane?.cwd,
        splitDirection: direction,
        targetPaneId: activeWorkspace.activePaneId || undefined,
      });
    },
    [activeWorkspace.activePaneId, activeWorkspace.panes, spawnNewPane]
  );

  const resizeSplit = useCallback(
    (splitId: string, newRatio: number) => {
      const clamped = Math.max(0.15, Math.min(0.85, newRatio));
      updateActiveWorkspace((ws) => {
        const updatedLayout = findAndReplaceNode(ws.layout, splitId, (node) => {
          if (node.type === 'split') {
            return { ...node, ratio: clamped };
          }
          return node;
        });

        return { ...ws, layout: updatedLayout };
      });
    },
    [updateActiveWorkspace]
  );

  const setActivePane = useCallback(
    (paneId: string) => {
      updateActiveWorkspace((ws) => ({
        ...ws,
        activePaneId: paneId,
      }));
    },
    [updateActiveWorkspace]
  );

  const toggleMaximize = useCallback(
    (paneId: string) => {
      updateActiveWorkspace((ws) => {
        const pane = ws.panes[paneId];
        if (!pane) return ws;

        return {
          ...ws,
          panes: {
            ...ws.panes,
            [paneId]: {
              ...pane,
              isMaximized: !pane.isMaximized,
            },
          },
        };
      });
    },
    [updateActiveWorkspace]
  );

  const movePane = useCallback(
    (sourcePaneId: string, targetPaneId: string, position: SnapPosition) => {
      updateActiveWorkspace((ws) => {
        // If moving same pane onto itself (unless workspace snap), ignore
        if (sourcePaneId === targetPaneId && !position.startsWith('workspace-')) {
          return ws;
        }

        const sourcePane = ws.panes[sourcePaneId];
        if (!sourcePane) return ws;

        // If source pane was floating or maximized, un-float / un-maximize when docked into tiling
        const updatedPanes = {
          ...ws.panes,
          [sourcePaneId]: {
            ...sourcePane,
            isFloating: false,
            isMaximized: false,
          },
        };

        // Swap positions
        if (position === 'swap') {
          if (!targetPaneId || !ws.panes[targetPaneId]) return ws;
          const newLayout = swapPanesInLayout(ws.layout, sourcePaneId, targetPaneId);
          return {
            ...ws,
            panes: updatedPanes,
            layout: newLayout,
            activePaneId: sourcePaneId,
          };
        }

        // Remove source from existing layout first
        const treeWithoutSource = removePaneFromLayout(ws.layout, sourcePaneId);
        const sourceNode: LayoutNodePane = {
          type: 'pane',
          id: `node-${Date.now()}-${Math.random().toString(36).substring(2, 6)}`,
          paneId: sourcePaneId,
        };

        // Workspace-level Snapping (snap to half of whole workspace)
        if (position.startsWith('workspace-')) {
          if (!treeWithoutSource) {
            return {
              ...ws,
              panes: updatedPanes,
              layout: sourceNode,
              activePaneId: sourcePaneId,
            };
          }

          const splitId = `split-${Date.now()}-${Math.random().toString(36).substring(2, 6)}`;
          let newLayout: LayoutNode;

          if (position === 'workspace-left') {
            newLayout = {
              type: 'split',
              id: splitId,
              direction: 'horizontal',
              ratio: 0.5,
              first: sourceNode,
              second: treeWithoutSource,
            };
          } else if (position === 'workspace-right') {
            newLayout = {
              type: 'split',
              id: splitId,
              direction: 'horizontal',
              ratio: 0.5,
              first: treeWithoutSource,
              second: sourceNode,
            };
          } else if (position === 'workspace-top') {
            newLayout = {
              type: 'split',
              id: splitId,
              direction: 'vertical',
              ratio: 0.5,
              first: sourceNode,
              second: treeWithoutSource,
            };
          } else {
            // workspace-bottom
            newLayout = {
              type: 'split',
              id: splitId,
              direction: 'vertical',
              ratio: 0.5,
              first: treeWithoutSource,
              second: sourceNode,
            };
          }

          return {
            ...ws,
            panes: updatedPanes,
            layout: newLayout,
            activePaneId: sourcePaneId,
          };
        }

        // Relative pane snapping ('left' | 'right' | 'top' | 'bottom')
        if (!treeWithoutSource) {
          return {
            ...ws,
            panes: updatedPanes,
            layout: sourceNode,
            activePaneId: sourcePaneId,
          };
        }

        const newLayout = insertPaneRelative(
          treeWithoutSource,
          targetPaneId,
          sourcePaneId,
          position as 'left' | 'right' | 'top' | 'bottom'
        );

        return {
          ...ws,
          panes: updatedPanes,
          layout: newLayout,
          activePaneId: sourcePaneId,
        };
      });
    },
    [updateActiveWorkspace]
  );

  const moveActivePaneSpatial = useCallback(
    (direction: 'left' | 'right' | 'up' | 'down') => {
      const activeId = activeWorkspace.activePaneId;
      if (!activeId) return;

      const paneIds = collectAllPaneIds(activeWorkspace.layout);
      if (paneIds.length <= 1) return;

      const currentIndex = paneIds.indexOf(activeId);
      if (currentIndex === -1) return;

      // Find neighbor to swap with
      let targetIndex = 0;
      if (direction === 'right' || direction === 'down') {
        targetIndex = (currentIndex + 1) % paneIds.length;
      } else {
        targetIndex = (currentIndex - 1 + paneIds.length) % paneIds.length;
      }

      const targetId = paneIds[targetIndex];
      if (targetId && targetId !== activeId) {
        movePane(activeId, targetId, 'swap');
      }
    },
    [activeWorkspace.activePaneId, activeWorkspace.layout, movePane]
  );

  const toggleFloating = useCallback(
    (paneId: string, initialRect?: PaneRect) => {
      updateActiveWorkspace((ws) => {
        const pane = ws.panes[paneId];
        if (!pane) return ws;

        const isCurrentlyFloating = !!pane.isFloating;

        if (isCurrentlyFloating) {
          // Dock back into layout
          const updatedPane = { ...pane, isFloating: false, isMaximized: false };
          const treeWithout = removePaneFromLayout(ws.layout, paneId);
          const sourceNode: LayoutNodePane = {
            type: 'pane',
            id: `node-${Date.now()}`,
            paneId,
          };

          let newLayout: LayoutNode;
          if (!treeWithout) {
            newLayout = sourceNode;
          } else {
            newLayout = {
              type: 'split',
              id: `split-${Date.now()}`,
              direction: 'horizontal',
              ratio: 0.5,
              first: treeWithout,
              second: sourceNode,
            };
          }

          return {
            ...ws,
            layout: newLayout,
            panes: {
              ...ws.panes,
              [paneId]: updatedPane,
            },
            activePaneId: paneId,
          };
        } else {
          // Detach from layout into floating mode
          const remainingLayout = removePaneFromLayout(ws.layout, paneId);

          const defaultRect: PaneRect = initialRect || {
            x: 80 + (Object.values(ws.panes).filter((p) => p.isFloating).length * 30),
            y: 60 + (Object.values(ws.panes).filter((p) => p.isFloating).length * 30),
            width: 580,
            height: 380,
          };

          const updatedPane = {
            ...pane,
            isFloating: true,
            isMaximized: false,
            floatingRect: defaultRect,
            zIndex: 100 + Object.keys(ws.panes).length,
          };

          return {
            ...ws,
            layout: remainingLayout,
            panes: {
              ...ws.panes,
              [paneId]: updatedPane,
            },
            activePaneId: paneId,
          };
        }
      });
    },
    [updateActiveWorkspace]
  );

  const updateFloatingRect = useCallback(
    (paneId: string, rect: PaneRect) => {
      updateActiveWorkspace((ws) => {
        const pane = ws.panes[paneId];
        if (!pane) return ws;

        return {
          ...ws,
          panes: {
            ...ws.panes,
            [paneId]: {
              ...pane,
              floatingRect: rect,
            },
          },
        };
      });
    },
    [updateActiveWorkspace]
  );

  const bringFloatingToFront = useCallback(
    (paneId: string) => {
      updateActiveWorkspace((ws) => {
        const maxZ = Math.max(
          100,
          ...Object.values(ws.panes).map((p) => p.zIndex || 100)
        );
        const pane = ws.panes[paneId];
        if (!pane) return ws;

        return {
          ...ws,
          panes: {
            ...ws.panes,
            [paneId]: {
              ...pane,
              zIndex: maxZ + 1,
            },
          },
          activePaneId: paneId,
        };
      });
    },
    [updateActiveWorkspace]
  );

  const navigatePaneFocus = useCallback(
    (direction: 'next' | 'prev') => {
      const paneIds = collectAllPaneIds(activeWorkspace.layout);
      if (paneIds.length === 0) return;

      const currentIndex = activeWorkspace.activePaneId
        ? paneIds.indexOf(activeWorkspace.activePaneId)
        : -1;

      let nextIndex = 0;
      if (direction === 'next') {
        nextIndex = (currentIndex + 1) % paneIds.length;
      } else {
        nextIndex = (currentIndex - 1 + paneIds.length) % paneIds.length;
      }

      setActivePane(paneIds[nextIndex]);
    },
    [activeWorkspace.activePaneId, activeWorkspace.layout, setActivePane]
  );

  const createNewWorkspace = useCallback((name?: string) => {
    setWorkspaces((prev) => {
      const num = prev.length + 1;
      const wsId = `ws-${Date.now()}`;
      const safeName = (typeof name === 'string' && name.trim()) ? name.trim() : `${num}: Workspace`;
      const newWs: Workspace = {
        id: wsId,
        name: safeName,
        layout: null,
        panes: {},
        activePaneId: null,
      };
      setActiveWorkspaceId(wsId);
      return [...prev, newWs];
    });
  }, []);

  const switchWorkspace = useCallback((id: string) => {
    setActiveWorkspaceId(id);
  }, []);

  const deleteWorkspace = useCallback((id: string) => {
    setWorkspaces((prev) => {
      if (prev.length <= 1) return prev;
      const filtered = prev.filter((w) => w.id !== id);
      return filtered;
    });
    setActiveWorkspaceId((curr) => {
      if (curr === id) {
        return workspaces[0]?.id || 'ws-1';
      }
      return curr;
    });
  }, [workspaces]);

  const equalizeSplits = useCallback(() => {
    updateActiveWorkspace((ws) => {
      if (!ws.layout) return ws;
      return {
        ...ws,
        layout: equalizeTreeSplits(ws.layout),
      };
    });
  }, [updateActiveWorkspace]);

  const rotateLayout = useCallback(() => {
    updateActiveWorkspace((ws) => {
      if (!ws.layout) return ws;
      return {
        ...ws,
        layout: rotateTreeDirections(ws.layout),
      };
    });
  }, [updateActiveWorkspace]);

  const renameWorkspace = useCallback((id: string, newName: string) => {
    setWorkspaces((prev) =>
      prev.map((w) => (w.id === id ? { ...w, name: newName.trim() || w.name } : w))
    );
  }, []);

  const restartPaneSession = useCallback(
    async (paneId: string) => {
      const pane = activeWorkspace.panes[paneId];
      if (!pane) return;

      try {
        if (pane.sessionId) {
          await killSession(pane.sessionId).catch(() => {});
        }

        const session = await spawnSession({
          agent: pane.agent,
          profileId: pane.profileId,
          cwd: pane.cwd,
          args: pane.args,
        });

        updateActiveWorkspace((ws) => {
          const currentPane = ws.panes[paneId];
          if (!currentPane) return ws;

          return {
            ...ws,
            panes: {
              ...ws.panes,
              [paneId]: {
                ...currentPane,
                sessionId: session.id,
                title: session.title,
                status: 'running',
              },
            },
          };
        });
      } catch (e) {
        console.error('Failed to restart pane session:', e);
      }
    },
    [activeWorkspace.panes, updateActiveWorkspace]
  );

  const broadcastInput = useCallback(
    (targetPaneIds: string[], data: string) => {
      targetPaneIds.forEach((pid) => {
        const pane = activeWorkspace.panes[pid];
        if (pane && pane.sessionId) {
          wsClient.sendPtyInput(pane.sessionId, data);
        }
      });
    },
    [activeWorkspace.panes]
  );

  return {
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    switchWorkspace,
    createNewWorkspace,
    deleteWorkspace,
    renameWorkspace,
    spawnNewPane,
    closePane,
    splitActivePane,
    resizeSplit,
    equalizeSplits,
    rotateLayout,
    restartPaneSession,
    broadcastInput,
    setActivePane,
    toggleMaximize,
    movePane,
    moveActivePaneSpatial,
    toggleFloating,
    updateFloatingRect,
    bringFloatingToFront,
    navigatePaneFocus,
  };
}

