import React, { useState, useEffect } from 'react';
import {
  X,
  GitBranch,
  RefreshCw,
  Plus,
  Minus,
  RotateCcw,
  Check,
  ChevronDown,
  ChevronRight,
  GitCommit as CommitIcon,
  FileCode,
  FilePlus,
  FileX,
  FileEdit,
  ArrowUp,
  ArrowDown,
  Archive,
  FolderSync,
} from 'lucide-react';
import { GitStatus, GitCommit, GitFileStatus } from '../types';
import {
  fetchGitStatus,
  fetchGitLog,
  fetchGitDiff,
  fetchGitCommitDiff,
  gitStage,
  gitUnstage,
  gitDiscard,
  gitCommit,
  gitPush,
  gitPull,
  gitStash,
  gitStashPop,
  fetchGitBranches,
  gitCheckout,
} from '../services/api';
import { wsClient } from '../services/websocket';
import { DiffModal } from './DiffModal';

interface GitPanelProps {
  isOpen: boolean;
  onClose: () => void;
  activeCwd: string;
  onStatusChange: (status: GitStatus) => void;
}

export const GitPanel: React.FC<GitPanelProps> = ({
  isOpen,
  onClose,
  activeCwd,
  onStatusChange,
}) => {
  const [status, setStatus] = useState<GitStatus | null>(null);
  const [commits, setCommits] = useState<GitCommit[]>([]);
  const [branches, setBranches] = useState<string[]>([]);
  const [commitMessage, setCommitMessage] = useState<string>('');
  const [isStagedCollapsed, setIsStagedCollapsed] = useState<boolean>(false);
  const [isUnstagedCollapsed, setIsUnstagedCollapsed] = useState<boolean>(false);
  const [isCommitsCollapsed, setIsCommitsCollapsed] = useState<boolean>(false);
  const [isRefreshing, setIsRefreshing] = useState<boolean>(false);
  const [isCommitting, setIsCommitting] = useState<boolean>(false);
  const [isSyncing, setIsSyncing] = useState<boolean>(false);

  // Diff Modal State
  const [diffModalFile, setDiffModalFile] = useState<string | null>(null);
  const [diffContent, setDiffContent] = useState<string>('');
  const [diffIsStaged, setDiffIsStaged] = useState<boolean>(false);

  const refreshGit = async () => {
    if (!activeCwd) return;
    setIsRefreshing(true);
    try {
      const [newStatus, newCommits, branchList] = await Promise.all([
        fetchGitStatus(activeCwd),
        fetchGitLog(activeCwd, 15),
        fetchGitBranches(activeCwd),
      ]);
      setStatus(newStatus);
      setCommits(newCommits);
      setBranches(branchList);
      onStatusChange(newStatus);
    } catch (e) {
      console.warn('Failed to refresh git:', e);
    } finally {
      setIsRefreshing(false);
    }
  };

  useEffect(() => {
    if (isOpen) {
      refreshGit();
    }
  }, [isOpen, activeCwd]);

  // Subscribe to live file change events from backend
  useEffect(() => {
    const unsub = wsClient.subscribe((msg) => {
      if (msg.type === 'git:changed' || msg.type === 'cwd:changed') {
        refreshGit();
      }
    });
    return unsub;
  }, [activeCwd]);

  const handleStageFile = async (e: React.MouseEvent, path: string) => {
    e.stopPropagation();
    await gitStage(activeCwd, path);
    refreshGit();
  };

  const handleUnstageFile = async (e: React.MouseEvent, path: string) => {
    e.stopPropagation();
    await gitUnstage(activeCwd, path);
    refreshGit();
  };

  const handleDiscardFile = async (e: React.MouseEvent, path: string) => {
    e.stopPropagation();
    if (window.confirm(`Discard changes in ${path}?`)) {
      await gitDiscard(activeCwd, path);
      refreshGit();
    }
  };

  const handleStageAll = async () => {
    await gitStage(activeCwd);
    refreshGit();
  };

  const handleUnstageAll = async () => {
    await gitUnstage(activeCwd);
    refreshGit();
  };

  const handleCommit = async (autoStage = false) => {
    if (!commitMessage.trim()) return;
    setIsCommitting(true);
    try {
      if (autoStage) {
        await gitStage(activeCwd);
      }
      await gitCommit(activeCwd, commitMessage.trim());
      setCommitMessage('');
      refreshGit();
    } catch (e: any) {
      alert(e.message || 'Commit failed');
    } finally {
      setIsCommitting(false);
    }
  };

  const handleOpenDiff = async (file: GitFileStatus, staged: boolean) => {
    try {
      const diff = await fetchGitDiff(activeCwd, file.path, staged);
      setDiffModalFile(file.path);
      setDiffContent(diff);
      setDiffIsStaged(staged);
    } catch (e) {
      console.error('Failed to load diff:', e);
    }
  };

  const handleBranchChange = async (newBranch: string) => {
    if (newBranch === status?.branch) return;
    try {
      await gitCheckout(activeCwd, newBranch);
      refreshGit();
    } catch (e: any) {
      alert(e.message || 'Checkout failed');
    }
  };

  const handlePush = async () => {
    setIsSyncing(true);
    try {
      await gitPush(activeCwd);
      refreshGit();
    } catch (e: any) {
      alert(e.message || 'Git Push failed');
    } finally {
      setIsSyncing(false);
    }
  };

  const handlePull = async () => {
    setIsSyncing(true);
    try {
      await gitPull(activeCwd);
      refreshGit();
    } catch (e: any) {
      alert(e.message || 'Git Pull failed');
    } finally {
      setIsSyncing(false);
    }
  };

  const handleStash = async () => {
    const msg = prompt('Enter stash message (optional):');
    try {
      await gitStash(activeCwd, msg || undefined);
      refreshGit();
    } catch (e: any) {
      alert(e.message || 'Git Stash failed');
    }
  };

  const handleStashPop = async () => {
    try {
      await gitStashPop(activeCwd);
      refreshGit();
    } catch (e: any) {
      alert(e.message || 'Git Stash Pop failed');
    }
  };

  const handleOpenCommitDiff = async (commit: GitCommit) => {
    try {
      const diff = await fetchGitCommitDiff(activeCwd, commit.hash);
      setDiffModalFile(`Commit ${commit.shortHash}: ${commit.message}`);
      setDiffContent(diff);
      setDiffIsStaged(false);
    } catch (e) {
      console.error('Failed to load commit diff:', e);
    }
  };

  if (!isOpen) return null;

  const staged = status?.staged || [];
  const unstaged = [...(status?.unstaged || []), ...(status?.untracked || [])];

  const getStatusIcon = (fileStatus: string) => {
    switch (fileStatus) {
      case 'added':
      case 'untracked':
        return <FilePlus className="w-3.5 h-3.5 text-accent-success flex-shrink-0" />;
      case 'deleted':
        return <FileX className="w-3.5 h-3.5 text-accent-error flex-shrink-0" />;
      case 'modified':
      default:
        return <FileEdit className="w-3.5 h-3.5 text-accent-amber flex-shrink-0" />;
    }
  };

  return (
    <>
      <aside className="w-80 h-full bg-bg-surface border-l border-border-subtle flex flex-col font-sans select-none animate-slide-left z-30 shadow-2xl">
        {/* Header Bar */}
        <div className="flex items-center justify-between px-3.5 h-11 border-b border-border-subtle bg-bg-card">
          <div className="flex items-center gap-2">
            <GitBranch className="w-4 h-4 text-accent-primary" />
            <span className="font-mono font-semibold text-xs text-fg-primary">Source Control</span>
          </div>

          <div className="flex items-center gap-1">
            {/* Pull */}
            <button
              onClick={handlePull}
              disabled={isSyncing}
              className={`p-1.5 rounded text-fg-muted hover:text-accent-primary hover:bg-bg-hover transition-colors ${
                isSyncing ? 'animate-pulse text-accent-primary' : ''
              }`}
              title="Pull from remote (git pull)"
            >
              <ArrowDown className="w-3.5 h-3.5" />
            </button>

            {/* Push */}
            <button
              onClick={handlePush}
              disabled={isSyncing}
              className={`p-1.5 rounded text-fg-muted hover:text-accent-primary hover:bg-bg-hover transition-colors ${
                isSyncing ? 'animate-pulse text-accent-primary' : ''
              }`}
              title="Push to remote (git push)"
            >
              <ArrowUp className="w-3.5 h-3.5" />
            </button>

            {/* Stash */}
            <button
              onClick={handleStash}
              className="p-1.5 rounded text-fg-muted hover:text-accent-amber hover:bg-bg-hover transition-colors"
              title="Stash uncommitted changes (git stash)"
            >
              <Archive className="w-3.5 h-3.5" />
            </button>

            {/* Pop Stash */}
            <button
              onClick={handleStashPop}
              className="p-1.5 rounded text-fg-muted hover:text-accent-success hover:bg-bg-hover transition-colors"
              title="Pop latest stash (git stash pop)"
            >
              <FolderSync className="w-3.5 h-3.5" />
            </button>

            <button
              onClick={refreshGit}
              disabled={isRefreshing}
              className={`p-1.5 rounded text-fg-muted hover:text-fg-primary hover:bg-bg-hover transition-colors ${
                isRefreshing ? 'animate-spin text-accent-primary' : ''
              }`}
              title="Refresh Git Status"
            >
              <RefreshCw className="w-3.5 h-3.5" />
            </button>

            <button
              onClick={onClose}
              className="p-1.5 rounded text-fg-muted hover:text-fg-primary hover:bg-bg-hover transition-colors"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* Branch Selector & Ahead/Behind indicator */}
        <div className="px-3.5 py-2 bg-bg-base border-b border-border-subtle flex items-center justify-between text-xs">
          <div className="flex items-center gap-1.5 min-w-0">
            <span className="text-[11px] text-fg-muted font-mono">Branch:</span>
            {branches.length > 1 ? (
              <select
                value={status?.branch || 'HEAD'}
                onChange={(e) => handleBranchChange(e.target.value)}
                className="bg-bg-card border border-border-subtle rounded px-2 py-0.5 text-xs font-mono text-accent-primary focus:outline-none focus:border-accent-primary truncate max-w-[140px]"
              >
                {branches.map((b) => (
                  <option key={b} value={b}>
                    {b}
                  </option>
                ))}
              </select>
            ) : (
              <span className="text-xs font-mono text-accent-primary font-medium">
                {status?.branch || 'main'}
              </span>
            )}
          </div>

          {status && (status.ahead > 0 || status.behind > 0) && (
            <div className="flex items-center gap-1 font-mono text-[10px]">
              {status.ahead > 0 && (
                <span className="text-accent-success flex items-center" title={`${status.ahead} commit(s) ahead of remote`}>
                  ↑{status.ahead}
                </span>
              )}
              {status.behind > 0 && (
                <span className="text-accent-amber flex items-center" title={`${status.behind} commit(s) behind remote`}>
                  ↓{status.behind}
                </span>
              )}
            </div>
          )}
        </div>

        {/* Main Content Area */}
        <div className="flex-1 overflow-y-auto p-3 space-y-4">
          {/* Commit Message Box */}
          <div className="space-y-2">
            <textarea
              value={commitMessage}
              onChange={(e) => setCommitMessage(e.target.value)}
              onKeyDown={(e) => {
                if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
                  e.preventDefault();
                  handleCommit(false);
                }
              }}
              placeholder="Commit message (Ctrl+Enter to commit)..."
              rows={2}
              className="w-full px-2.5 py-2 bg-bg-base border border-border-subtle rounded-md text-xs font-mono text-fg-primary placeholder-fg-dim focus:outline-none focus:border-accent-primary transition-colors resize-none"
            />

            <div className="flex gap-1.5">
              <button
                onClick={() => handleCommit(false)}
                disabled={!commitMessage.trim() || staged.length === 0 || isCommitting}
                className="flex-1 py-1.5 px-2.5 rounded-md bg-accent-primary/15 hover:bg-accent-primary/25 border border-accent-primary/30 text-accent-primary text-xs font-mono font-medium disabled:opacity-40 disabled:cursor-not-allowed transition-all flex items-center justify-center gap-1.5"
              >
                <Check className="w-3.5 h-3.5" />
                <span>Commit</span>
              </button>

              <button
                onClick={() => handleCommit(true)}
                disabled={!commitMessage.trim() || (staged.length === 0 && unstaged.length === 0) || isCommitting}
                className="py-1.5 px-2.5 rounded-md bg-bg-card hover:bg-bg-hover border border-border-subtle text-fg-secondary text-xs font-mono disabled:opacity-40 disabled:cursor-not-allowed transition-all"
                title="Stage All & Commit"
              >
                Commit All
              </button>
            </div>
          </div>

          {/* Staged Changes Accordion */}
          <div className="space-y-1">
            <div
              onClick={() => setIsStagedCollapsed(!isStagedCollapsed)}
              className="flex items-center justify-between text-xs font-mono text-fg-muted hover:text-fg-primary cursor-pointer py-1"
            >
              <div className="flex items-center gap-1">
                {isStagedCollapsed ? <ChevronRight className="w-3.5 h-3.5" /> : <ChevronDown className="w-3.5 h-3.5" />}
                <span className="font-semibold text-fg-secondary">STAGED CHANGES</span>
                <span className="text-[10px] px-1.5 py-0.2 rounded bg-accent-success/10 text-accent-success font-bold">
                  {staged.length}
                </span>
              </div>

              {staged.length > 0 && (
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    handleUnstageAll();
                  }}
                  className="text-[10px] text-fg-dim hover:text-accent-amber p-1"
                  title="Unstage All"
                >
                  <Minus className="w-3 h-3" />
                </button>
              )}
            </div>

            {!isStagedCollapsed && (
              <div className="space-y-0.5 pl-2">
                {staged.length === 0 ? (
                  <div className="text-[11px] text-fg-dim py-1">No staged changes</div>
                ) : (
                  staged.map((file) => (
                    <div
                      key={file.path}
                      onClick={() => handleOpenDiff(file, true)}
                      className="group flex items-center justify-between px-2 py-1 rounded text-xs hover:bg-bg-card cursor-pointer"
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        {getStatusIcon(file.status)}
                        <span className="font-mono text-xs text-fg-primary truncate" title={file.path}>
                          {file.path}
                        </span>
                      </div>

                      <button
                        onClick={(e) => handleUnstageFile(e, file.path)}
                        className="opacity-0 group-hover:opacity-100 p-0.5 text-fg-muted hover:text-accent-amber"
                        title="Unstage file"
                      >
                        <Minus className="w-3 h-3" />
                      </button>
                    </div>
                  ))
                )}
              </div>
            )}
          </div>

          {/* Unstaged Changes Accordion */}
          <div className="space-y-1">
            <div
              onClick={() => setIsUnstagedCollapsed(!isUnstagedCollapsed)}
              className="flex items-center justify-between text-xs font-mono text-fg-muted hover:text-fg-primary cursor-pointer py-1"
            >
              <div className="flex items-center gap-1">
                {isUnstagedCollapsed ? <ChevronRight className="w-3.5 h-3.5" /> : <ChevronDown className="w-3.5 h-3.5" />}
                <span className="font-semibold text-fg-secondary">CHANGES</span>
                <span className="text-[10px] px-1.5 py-0.2 rounded bg-accent-amber/10 text-accent-amber font-bold">
                  {unstaged.length}
                </span>
              </div>

              {unstaged.length > 0 && (
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    handleStageAll();
                  }}
                  className="text-[10px] text-fg-dim hover:text-accent-success p-1"
                  title="Stage All"
                >
                  <Plus className="w-3 h-3" />
                </button>
              )}
            </div>

            {!isUnstagedCollapsed && (
              <div className="space-y-0.5 pl-2">
                {unstaged.length === 0 ? (
                  <div className="text-[11px] text-fg-dim py-1">Working tree clean</div>
                ) : (
                  unstaged.map((file) => (
                    <div
                      key={file.path}
                      onClick={() => handleOpenDiff(file, false)}
                      className="group flex items-center justify-between px-2 py-1 rounded text-xs hover:bg-bg-card cursor-pointer"
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        {getStatusIcon(file.status)}
                        <span className="font-mono text-xs text-fg-primary truncate" title={file.path}>
                          {file.path}
                        </span>
                      </div>

                      <div className="flex items-center gap-1 opacity-0 group-hover:opacity-100">
                        <button
                          onClick={(e) => handleDiscardFile(e, file.path)}
                          className="p-0.5 text-fg-muted hover:text-accent-error"
                          title="Discard changes"
                        >
                          <RotateCcw className="w-3 h-3" />
                        </button>
                        <button
                          onClick={(e) => handleStageFile(e, file.path)}
                          className="p-0.5 text-fg-muted hover:text-accent-success"
                          title="Stage file"
                        >
                          <Plus className="w-3 h-3" />
                        </button>
                      </div>
                    </div>
                  ))
                )}
              </div>
            )}
          </div>

          {/* Recent Commits Accordion */}
          <div className="space-y-1 pt-2 border-t border-border-subtle">
            <div
              onClick={() => setIsCommitsCollapsed(!isCommitsCollapsed)}
              className="flex items-center justify-between text-xs font-mono text-fg-muted hover:text-fg-primary cursor-pointer py-1"
            >
              <div className="flex items-center gap-1">
                {isCommitsCollapsed ? <ChevronRight className="w-3.5 h-3.5" /> : <ChevronDown className="w-3.5 h-3.5" />}
                <span className="font-semibold text-fg-secondary">RECENT COMMITS</span>
              </div>
            </div>

            {!isCommitsCollapsed && (
              <div className="space-y-1.5 pl-2">
                {commits.length === 0 ? (
                  <div className="text-[11px] text-fg-dim py-1">No recent commits</div>
                ) : (
                  commits.map((c) => (
                    <div
                      key={c.hash}
                      onClick={() => handleOpenCommitDiff(c)}
                      className="p-2 rounded bg-bg-base border border-border-subtle hover:border-accent-primary/40 hover:bg-bg-card transition-all cursor-pointer text-xs space-y-1 group"
                      title="Click to view commit diff & details"
                    >
                      <div className="flex items-center justify-between">
                        <div className="flex items-center gap-1.5">
                          <CommitIcon className="w-3 h-3 text-accent-primary group-hover:rotate-12 transition-transform" />
                          <span className="font-mono text-[10px] text-accent-primary font-bold">
                            {c.shortHash}
                          </span>
                        </div>
                        <span className="text-[10px] text-fg-dim font-mono">{c.date}</span>
                      </div>
                      <div className="text-[11px] text-fg-secondary group-hover:text-fg-primary font-mono truncate" title={c.message}>
                        {c.message}
                      </div>
                    </div>
                  ))
                )}
              </div>
            )}
          </div>
        </div>
      </aside>

      {/* Diff Viewer Modal */}
      <DiffModal
        isOpen={!!diffModalFile}
        filePath={diffModalFile || ''}
        diff={diffContent}
        isStaged={diffIsStaged}
        onClose={() => setDiffModalFile(null)}
        onStage={async () => {
          if (diffModalFile) {
            await gitStage(activeCwd, diffModalFile);
            setDiffModalFile(null);
            refreshGit();
          }
        }}
        onUnstage={async () => {
          if (diffModalFile) {
            await gitUnstage(activeCwd, diffModalFile);
            setDiffModalFile(null);
            refreshGit();
          }
        }}
        onDiscard={async () => {
          if (diffModalFile && window.confirm(`Discard changes in ${diffModalFile}?`)) {
            await gitDiscard(activeCwd, diffModalFile);
            setDiffModalFile(null);
            refreshGit();
          }
        }}
      />
    </>
  );
};
