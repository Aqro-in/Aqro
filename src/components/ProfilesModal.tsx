import React, { useState, useEffect } from 'react';
import {
  X,
  Users,
  Plus,
  Trash2,
  CheckCircle2,
  ShieldCheck,
  Star,
  Play,
  Key,
} from 'lucide-react';
import { Profile, AgentType } from '../types';
import {
  fetchProfiles,
  createProfile,
  updateProfile,
  deleteProfile,
} from '../services/api';

interface ProfilesModalProps {
  isOpen: boolean;
  onClose: () => void;
  onReAuthenticate: (profile: Profile) => void;
  onProfilesUpdated: () => void;
}

export const ProfilesModal: React.FC<ProfilesModalProps> = ({
  isOpen,
  onClose,
  onReAuthenticate,
  onProfilesUpdated,
}) => {
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [activeTab, setActiveTab] = useState<AgentType>('agy');
  const [isCreating, setIsCreating] = useState<boolean>(false);
  const [alias, setAlias] = useState<string>('');
  const [name, setName] = useState<string>('');
  const [description, setDescription] = useState<string>('');
  const [customEnv, setCustomEnv] = useState<string>('');
  const [error, setError] = useState<string | null>(null);

  const loadProfiles = () => {
    fetchProfiles()
      .then((p) => {
        setProfiles(p);
        onProfilesUpdated();
      })
      .catch((e) => console.error('Failed to load profiles:', e));
  };

  useEffect(() => {
    if (isOpen) {
      loadProfiles();
      setIsCreating(false);
      setError(null);
    }
  }, [isOpen]);

  if (!isOpen) return null;

  const currentProfiles = profiles.filter((p) => p.agent === activeTab);

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);

    if (!alias.trim()) {
      setError('Profile alias is required');
      return;
    }

    try {
      const envObj: Record<string, string> = {};
      if (customEnv.trim()) {
        customEnv.split('\n').forEach((line) => {
          const [k, ...v] = line.split('=');
          if (k && v.length > 0) {
            envObj[k.trim()] = v.join('=').trim();
          }
        });
      }

      await createProfile({
        agent: activeTab,
        alias: alias.trim(),
        name: name.trim() || alias.trim(),
        description: description.trim(),
        env: envObj,
      });

      setAlias('');
      setName('');
      setDescription('');
      setCustomEnv('');
      setIsCreating(false);
      loadProfiles();
    } catch (err: any) {
      setError(err.message || 'Failed to create profile');
    }
  };

  const handleDelete = async (id: string) => {
    if (window.confirm('Delete this account profile?')) {
      await deleteProfile(id);
      loadProfiles();
    }
  };

  const handleSetDefault = async (profile: Profile) => {
    await updateProfile(profile.id, { isDefault: true });
    loadProfiles();
  };

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-2xl bg-bg-surface border border-border-muted rounded-xl shadow-modal overflow-hidden flex flex-col max-h-[85vh] font-sans animate-slide-up"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 h-12 border-b border-border-subtle bg-bg-card">
          <div className="flex items-center gap-2">
            <Users className="w-4 h-4 text-accent-secondary" />
            <h3 className="text-xs font-semibold text-fg-primary font-mono">
              Multi-Account Profile Isolation
            </h3>
          </div>
          <button
            onClick={onClose}
            className="p-1 text-fg-muted hover:text-fg-primary rounded hover:bg-bg-hover transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Agent Tabs */}
        <div className="flex items-center gap-1 px-5 pt-3 border-b border-border-subtle bg-bg-base text-xs font-mono">
          {(['agy', 'claude', 'opencode', 'hermes'] as AgentType[]).map((agent) => (
            <button
              key={agent}
              onClick={() => {
                setActiveTab(agent);
                setIsCreating(false);
                setError(null);
              }}
              className={`px-3 py-1.5 border-b-2 font-medium transition-colors ${
                activeTab === agent
                  ? 'border-accent-secondary text-fg-primary'
                  : 'border-transparent text-fg-muted hover:text-fg-secondary'
              }`}
            >
              {agent.toUpperCase()}
            </button>
          ))}
        </div>

        {/* Modal Body */}
        <div className="p-5 overflow-y-auto space-y-4 flex-1">
          {/* Action Bar */}
          <div className="flex items-center justify-between">
            <span className="text-xs text-fg-muted">
              {currentProfiles.length} isolated profile(s) configured
            </span>
            <button
              onClick={() => setIsCreating(!isCreating)}
              className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-accent-secondary/15 hover:bg-accent-secondary/25 border border-accent-secondary/30 text-accent-secondary text-xs font-mono font-medium transition-all"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>{isCreating ? 'Cancel' : 'New Profile'}</span>
            </button>
          </div>

          {/* Creation Form */}
          {isCreating && (
            <form onSubmit={handleCreate} className="p-4 rounded-lg bg-bg-card border border-border-subtle space-y-3">
              <span className="text-xs font-mono font-semibold text-fg-primary block">
                Create {activeTab.toUpperCase()} Profile
              </span>

              {error && (
                <div className="p-2 rounded bg-accent-error/10 border border-accent-error/30 text-accent-error text-xs">
                  {error}
                </div>
              )}

              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                    Profile Alias *
                  </label>
                  <input
                    type="text"
                    value={alias}
                    onChange={(e) => setAlias(e.target.value)}
                    placeholder="work or personal"
                    className="w-full px-2.5 py-1.5 bg-bg-base border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-secondary"
                  />
                </div>
                <div>
                  <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                    Friendly Name
                  </label>
                  <input
                    type="text"
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder="Work Enterprise Account"
                    className="w-full px-2.5 py-1.5 bg-bg-base border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-secondary"
                  />
                </div>
              </div>

              <div>
                <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                  Custom Environment Variables (KEY=VALUE per line)
                </label>
                <textarea
                  value={customEnv}
                  onChange={(e) => setCustomEnv(e.target.value)}
                  placeholder="GOOGLE_CLOUD_PROJECT=my-prod-project"
                  rows={2}
                  className="w-full px-2.5 py-1.5 bg-bg-base border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-secondary resize-none"
                />
              </div>

              <div className="flex justify-end gap-2 pt-2">
                <button
                  type="button"
                  onClick={() => setIsCreating(false)}
                  className="px-3 py-1 text-xs text-fg-muted hover:text-fg-primary"
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  className="px-3.5 py-1 rounded-md bg-accent-secondary hover:bg-accent-secondary/90 text-white font-mono text-xs font-medium"
                >
                  Save Profile
                </button>
              </div>
            </form>
          )}

          {/* Profiles Grid */}
          <div className="space-y-2">
            {currentProfiles.length === 0 && !isCreating ? (
              <div className="text-center py-8 text-xs text-fg-dim">
                No custom profiles for {activeTab.toUpperCase()}. Sessions use default system credentials.
              </div>
            ) : (
              currentProfiles.map((p) => (
                <div
                  key={p.id}
                  className="flex items-center justify-between p-3 rounded-lg bg-bg-card border border-border-subtle hover:border-border-muted transition-all"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <div className="p-2 rounded-md bg-bg-surface text-accent-secondary border border-border-subtle">
                      <Key className="w-3.5 h-3.5" />
                    </div>
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="font-mono text-xs font-semibold text-fg-primary">{p.alias}</span>
                        {p.isDefault && (
                          <span className="text-[10px] px-1.5 py-0.2 rounded bg-accent-secondary/15 text-accent-secondary font-mono">
                            Default
                          </span>
                        )}
                      </div>
                      <div className="text-[11px] text-fg-muted truncate">{p.name || p.alias}</div>
                    </div>
                  </div>

                  <div className="flex items-center gap-1.5">
                    {!p.isDefault && (
                      <button
                        onClick={() => handleSetDefault(p)}
                        className="px-2 py-1 rounded bg-bg-base hover:bg-bg-hover text-fg-muted hover:text-fg-primary text-[11px] font-mono border border-border-subtle transition-colors"
                        title="Make Default Profile"
                      >
                        Set Default
                      </button>
                    )}

                    <button
                      onClick={() => onReAuthenticate(p)}
                      className="flex items-center gap-1 px-2.5 py-1 rounded bg-accent-secondary/15 hover:bg-accent-secondary/25 text-accent-secondary text-[11px] font-mono font-medium border border-accent-secondary/30 transition-colors"
                    >
                      <Play className="w-3 h-3" />
                      <span>Launch</span>
                    </button>

                    <button
                      onClick={() => handleDelete(p.id)}
                      className="p-1 text-fg-dim hover:text-accent-error rounded hover:bg-bg-hover transition-colors"
                      title="Delete Profile"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
