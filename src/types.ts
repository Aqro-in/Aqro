import {
  AgentType,
  AgentInfo,
  Profile,
  Skill,
  SkillSource,
  MarketplaceSkill,
  Project,
  PtySession,
  GitStatus,
  GitCommit,
  GitFileStatus,
} from '../server/types';

export type {
  AgentType,
  AgentInfo,
  Profile,
  Skill,
  SkillSource,
  MarketplaceSkill,
  Project,
  PtySession,
  GitStatus,
  GitCommit,
  GitFileStatus,
};

export type SplitDirection = 'horizontal' | 'vertical';

export interface LayoutNodePane {
  type: 'pane';
  id: string;
  paneId: string;
}

export interface LayoutNodeSplit {
  type: 'split';
  id: string;
  direction: SplitDirection;
  ratio: number; // 0.1 to 0.9, default 0.5
  first: LayoutNode;
  second: LayoutNode;
}

export type LayoutNode = LayoutNodePane | LayoutNodeSplit;

export interface PaneRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type SnapPosition =
  | 'left'
  | 'right'
  | 'top'
  | 'bottom'
  | 'swap'
  | 'workspace-left'
  | 'workspace-right'
  | 'workspace-top'
  | 'workspace-bottom';

export interface SnapTarget {
  type: 'pane' | 'workspace';
  targetPaneId?: string;
  position: SnapPosition;
  rect: { top: number; left: number; width: number; height: number };
  label: string;
}

export interface PaneState {
  id: string;
  sessionId: string;
  agent: AgentType;
  title: string;
  profileId?: string;
  profileAlias?: string;
  cwd: string;
  args?: string[];
  isMaximized?: boolean;
  isFloating?: boolean;
  floatingRect?: PaneRect;
  zIndex?: number;
  status: 'running' | 'exited';
}

export interface Workspace {
  id: string;
  name: string;
  layout: LayoutNode | null;
  panes: Record<string, PaneState>;
  activePaneId: string | null;
}

// ── Phase 2: Multi-Step Project Wizard ──

export interface AgentWindowConfig {
  agent: AgentType;
  count: number; // 0–5
}

export type TemplateType = 'empty' | 'react-vite' | 'node-ts' | 'python-fastapi';

export interface NewProjectWizardState {
  // Step 1
  name: string;
  path: string;
  // Step 2
  template: TemplateType;
  // Step 3
  agentWindows: Record<AgentType, number>;
  // Step 4
  skills: string[];
  attachedPromptIds: string[];
}

// ── Phase 3: Prompt Vault ──

export interface SavedPrompt {
  id: string;
  title: string;
  category: string;
  content: string;
  tags: string[];
  createdAt: number;
  updatedAt: number;
}

export type PromptCategory = 'debugging' | 'architecture' | 'testing' | 'security' | 'performance' | 'custom';

