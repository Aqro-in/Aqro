import React, { useState, useEffect } from 'react';
import {
  X,
  Terminal,
  Sparkles,
  ShieldCheck,
  Folder,
  Columns,
  Rows,
  Check,
} from 'lucide-react';
import { AgentInfo, Profile, SplitDirection, AgentType } from '../types';
import { fetchAgents, fetchProfiles } from '../services/api';

interface SessionLauncherModalProps {
  isOpen: boolean;
  onClose: () => void;
  onLaunch: (params: {
    agent: AgentType;
    profileId?: string;
    cwd?: string;
    args?: string[];
    splitDirection?: SplitDirection;
  }) => void;
  defaultCwd: string;
}

export const SessionLauncherModal: React.FC<SessionLauncherModalProps> = ({
  isOpen,
  onClose,
  onLaunch,
  defaultCwd,
}) => {
  const [agents, setAgents] = useState<AgentInfo[]>([]);
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [selectedAgent, setSelectedAgent] = useState<AgentType>('agy');
  const [selectedProfileId, setSelectedProfileId] = useState<string>('');
  const [cwd, setCwd] = useState<string>(defaultCwd);
  const [splitDirection, setSplitDirection] = useState<SplitDirection>('horizontal');
  const [skipPermissions, setSkipPermissions] = useState<boolean>(true);
  const [reasoningEffort, setReasoningEffort] = useState<'low' | 'medium' | 'high'>('high');
  const [customArgs, setCustomArgs] = useState<string>('');

  useEffect(() => {
    if (isOpen) {
      Promise.all([fetchAgents(), fetchProfiles()])
        .then(([agentList, profileList]) => {
          setAgents(agentList);
          setProfiles(profileList);

          const firstDetected = agentList.find((a) => a.detected);
          if (firstDetected) {
            setSelectedAgent(firstDetected.id);
          }

          const defaultProf = profileList.find((p) => p.agent === 'agy' && p.isDefault) || profileList.find((p) => p.agent === 'agy');
          if (defaultProf) {
            setSelectedProfileId(defaultProf.id);
          }
        });
    }
  }, [isOpen]);

  useEffect(() => {
    setCwd(defaultCwd);
  }, [defaultCwd]);

  useEffect(() => {
    const agentProfiles = profiles.filter((p) => p.agent === selectedAgent);
    if (agentProfiles.length > 0) {
      const def = agentProfiles.find((p) => p.isDefault) || agentProfiles[0];
      setSelectedProfileId(def.id);
    } else {
      setSelectedProfileId('');
    }
  }, [selectedAgent, profiles]);

  if (!isOpen) return null;

  const currentAgentInfo = agents.find((a) => a.id === selectedAgent);
  const agentProfiles = profiles.filter((p) => p.agent === selectedAgent);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();

    const args: string[] = [];
    if (selectedAgent === 'agy') {
      if (skipPermissions) {
        args.push('--dangerously-skip-permissions');
      }
      if (reasoningEffort) {
        args.push('--effort', reasoningEffort);
      }
    }

    if (customArgs.trim()) {
      args.push(...customArgs.trim().split(/\s+/));
    }

    onLaunch({
      agent: selectedAgent,
      profileId: selectedProfileId || undefined,
      cwd: cwd.trim() || undefined,
      args: args.length > 0 ? args : undefined,
      splitDirection,
    });

    onClose();
  };

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg bg-bg-surface border border-border-muted rounded-xl shadow-modal overflow-hidden flex flex-col font-sans animate-slide-up"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 h-12 border-b border-border-subtle bg-bg-card">
          <div className="flex items-center gap-2">
            <Terminal className="w-4 h-4 text-accent-primary" />
            <h3 className="text-xs font-semibold text-fg-primary font-mono">
              New Agent Session
            </h3>
          </div>
          <button
            onClick={onClose}
            className="p-1 text-fg-muted hover:text-fg-primary rounded hover:bg-bg-hover transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Form Body */}
        <form onSubmit={handleSubmit} className="p-5 space-y-4 text-xs">
          {/* Agent Selection Cards */}
          <div className="space-y-1.5">
            <label className="block text-[11px] font-mono text-fg-secondary">
              Select Agent CLI
            </label>
            <div className="grid grid-cols-2 gap-2">
              {agents.map((a) => {
                const isSelected = selectedAgent === a.id;
                return (
                  <div
                    key={a.id}
                    onClick={() => setSelectedAgent(a.id)}
                    className={`flex items-center justify-between p-2.5 rounded-lg border cursor-pointer transition-all ${
                      isSelected
                        ? 'bg-bg-hover border-accent-primary text-fg-primary'
                        : 'bg-bg-card border-border-subtle text-fg-secondary hover:border-border-muted hover:text-fg-primary'
                    }`}
                  >
                    <div className="min-w-0">
                      <div className="font-mono text-xs font-medium truncate">{a.name}</div>
                      <div className="text-[10px] text-fg-dim font-mono">{a.command}</div>
                    </div>
                    {a.detected && (
                      <span className="w-1.5 h-1.5 rounded-full bg-accent-success flex-shrink-0" title="Detected on system" />
                    )}
                  </div>
                );
              })}
            </div>
          </div>

          {/* Account Profile Selector */}
          {agentProfiles.length > 0 && (
            <div className="space-y-1.5">
              <label className="block text-[11px] font-mono text-fg-secondary">
                Account Profile
              </label>
              <select
                value={selectedProfileId}
                onChange={(e) => setSelectedProfileId(e.target.value)}
                className="w-full px-2.5 py-1.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-primary"
              >
                <option value="">Default Environment</option>
                {agentProfiles.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.alias} {p.name ? `(${p.name})` : ''} {p.isDefault ? '★ Default' : ''}
                  </option>
                ))}
              </select>
            </div>
          )}

          {/* Working Directory */}
          <div className="space-y-1.5">
            <label className="block text-[11px] font-mono text-fg-secondary">
              Working Directory
            </label>
            <div className="flex items-center gap-2">
              <input
                type="text"
                value={cwd}
                onChange={(e) => setCwd(e.target.value)}
                className="w-full px-2.5 py-1.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-primary"
                placeholder="C:\Projects\my-app"
              />
            </div>
          </div>

          {/* Split Direction */}
          <div className="space-y-1.5">
            <label className="block text-[11px] font-mono text-fg-secondary">
              Pane Placement
            </label>
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                onClick={() => setSplitDirection('horizontal')}
                className={`flex items-center justify-center gap-2 py-1.5 rounded-md border text-xs font-mono transition-colors ${
                  splitDirection === 'horizontal'
                    ? 'bg-bg-hover border-accent-primary text-accent-primary'
                    : 'bg-bg-card border-border-subtle text-fg-secondary hover:text-fg-primary'
                }`}
              >
                <Columns className="w-3.5 h-3.5" />
                <span>Split Right</span>
              </button>

              <button
                type="button"
                onClick={() => setSplitDirection('vertical')}
                className={`flex items-center justify-center gap-2 py-1.5 rounded-md border text-xs font-mono transition-colors ${
                  splitDirection === 'vertical'
                    ? 'bg-bg-hover border-accent-primary text-accent-primary'
                    : 'bg-bg-card border-border-subtle text-fg-secondary hover:text-fg-primary'
                }`}
              >
                <Rows className="w-3.5 h-3.5" />
                <span>Split Down</span>
              </button>
            </div>
          </div>

          {/* Agent-Specific Tuning */}
          {selectedAgent === 'agy' && (
            <div className="p-3 rounded-lg bg-bg-card border border-border-subtle space-y-2">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-mono text-fg-secondary">Skip Permission Prompts</span>
                <input
                  type="checkbox"
                  checked={skipPermissions}
                  onChange={(e) => setSkipPermissions(e.target.checked)}
                  className="rounded bg-bg-base border-border-muted text-accent-primary focus:ring-0"
                />
              </div>

              <div className="flex items-center justify-between pt-1 border-t border-border-subtle">
                <span className="text-[11px] font-mono text-fg-secondary">Reasoning Effort</span>
                <div className="flex gap-1">
                  {(['low', 'medium', 'high'] as const).map((lvl) => (
                    <button
                      type="button"
                      key={lvl}
                      onClick={() => setReasoningEffort(lvl)}
                      className={`px-2 py-0.5 rounded text-[10px] font-mono uppercase transition-colors ${
                        reasoningEffort === lvl
                          ? 'bg-accent-primary/20 text-accent-primary border border-accent-primary/30'
                          : 'bg-bg-base text-fg-dim hover:text-fg-secondary'
                      }`}
                    >
                      {lvl}
                    </button>
                  ))}
                </div>
              </div>
            </div>
          )}

          {/* Footer Actions */}
          <div className="flex items-center justify-end gap-2 pt-2 border-t border-border-subtle">
            <button
              type="button"
              onClick={onClose}
              className="px-3 py-1.5 rounded-md text-fg-muted hover:text-fg-primary text-xs font-mono"
            >
              Cancel
            </button>
            <button
              type="submit"
              className="px-4 py-1.5 rounded-md bg-accent-primary hover:bg-accent-primary/90 text-bg-base font-mono font-semibold text-xs transition-all shadow-sm"
            >
              Launch Session
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
