export type AgentType = 'agy' | 'claude' | 'opencode' | 'hermes' | 'custom';

export interface AgentInfo {
  id: AgentType;
  name: string;
  command: string;
  binaryPath: string | null;
  detected: boolean;
  version: string | null;
  description: string;
  defaultArgs: string[];
  supportsProfiles: boolean;
  badgeColor: string;
}

export interface Profile {
  id: string;
  agent: AgentType;
  alias: string;
  name: string;
  description: string;
  storagePath: string;
  env: Record<string, string>;
  defaultModel?: string;
  defaultArgs?: string[];
  isDefault: boolean;
  createdAt: string;
  updatedAt: string;
}

export type SkillSource = 'claude' | 'agy' | 'opensource';

export interface MarketplaceSkill {
  id: string;
  name: string;
  title: string;
  description: string;
  category: string;
  source: SkillSource;
  author: string;
  version: string;
  downloads: number;
  stars: number;
  triggerConditions: string[];
  tags: string[];
  content: string;
  isInstalled?: boolean;
}

export interface Skill {
  name: string;
  title: string;
  description: string;
  triggerConditions: string[];
  path: string;
  content: string;
  files: string[];
  tags: string[];
  updatedAt: string;
  source?: SkillSource;
}

export interface Project {
  id: string;
  name: string;
  path: string;
  activeSkills: string[];
  defaultAgent: AgentType;
  defaultProfileId?: string;
  lastOpened: string;
}

export interface PtySession {
  id: string;
  pid: number;
  title: string;
  agent: AgentType;
  profileId?: string;
  profileAlias?: string;
  cwd: string;
  args: string[];
  createdAt: number;
}

export interface GitFileStatus {
  path: string;
  status: 'M' | 'A' | 'D' | 'R' | 'C' | 'U' | '?' | '!';
  statusText: string;
  staged: boolean;
}

export interface GitStatus {
  branch: string;
  ahead: number;
  behind: number;
  staged: GitFileStatus[];
  unstaged: GitFileStatus[];
  untracked: GitFileStatus[];
  clean: boolean;
  repoRoot: string | null;
}

export interface GitCommit {
  hash: string;
  shortHash: string;
  author: string;
  date: string;
  message: string;
  refs?: string;
}
