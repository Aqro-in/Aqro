import React, { useState, useEffect } from 'react';
import {
  X,
  BookOpen,
  Plus,
  Trash2,
  Edit3,
  Check,
  Search,
  Tag,
  Zap,
  FolderPlus,
  FileText,
} from 'lucide-react';
import { Skill, AgentType } from '../types';
import { fetchSkills, saveSkill, deleteSkill, injectSkill, scaffoldProject } from '../services/api';

interface SkillLibraryModalProps {
  isOpen: boolean;
  onClose: () => void;
  activeCwd: string;
  onSkillsUpdated: () => void;
}

export const SkillLibraryModal: React.FC<SkillLibraryModalProps> = ({
  isOpen,
  onClose,
  activeCwd,
  onSkillsUpdated,
}) => {
  const [skills, setSkills] = useState<Skill[]>([]);
  const [searchQuery, setSearchQuery] = useState<string>('');
  const [selectedSkillName, setSelectedSkillName] = useState<string | null>(null);
  const [isEditing, setIsEditing] = useState<boolean>(false);
  const [isCreating, setIsCreating] = useState<boolean>(false);
  const [isScaffoldingProject, setIsScaffoldingProject] = useState<boolean>(false);

  // Edit / Create State
  const [editName, setEditName] = useState<string>('');
  const [editTitle, setEditTitle] = useState<string>('');
  const [editDesc, setEditDesc] = useState<string>('');
  const [editTriggers, setEditTriggers] = useState<string>('');
  const [editTags, setEditTags] = useState<string>('');
  const [editContent, setEditContent] = useState<string>('');

  // Scaffolding State
  const [scaffoldName, setScaffoldName] = useState<string>('my-agent-project');
  const [scaffoldTarget, setScaffoldTarget] = useState<string>(activeCwd || 'C:\\Projects');
  const [scaffoldSelectedSkills, setScaffoldSelectedSkills] = useState<string[]>([]);
  const [scaffoldAgent, setScaffoldAgent] = useState<AgentType>('agy');
  const [injectSuccess, setInjectSuccess] = useState<string | null>(null);

  const loadSkills = () => {
    fetchSkills()
      .then((s) => {
        setSkills(s);
        onSkillsUpdated();
        if (s.length > 0 && !selectedSkillName) {
          setSelectedSkillName(s[0].name);
        }
      })
      .catch((e) => console.error('Failed to load skills:', e));
  };

  useEffect(() => {
    if (isOpen) {
      loadSkills();
      setIsEditing(false);
      setIsCreating(false);
      setIsScaffoldingProject(false);
      setInjectSuccess(null);
    }
  }, [isOpen]);

  if (!isOpen) return null;

  const filteredSkills = skills.filter((s) => {
    const q = searchQuery.toLowerCase();
    return (
      s.name.toLowerCase().includes(q) ||
      s.title.toLowerCase().includes(q) ||
      s.description.toLowerCase().includes(q) ||
      s.tags.some((t) => t.toLowerCase().includes(q)) ||
      s.triggerConditions.some((tc) => tc.toLowerCase().includes(q))
    );
  });

  const activeSkill = skills.find((s) => s.name === selectedSkillName) || skills[0];

  const handleStartEdit = (skill: Skill) => {
    setEditName(skill.name);
    setEditTitle(skill.title);
    setEditDesc(skill.description);
    setEditTriggers(skill.triggerConditions.join(', '));
    setEditTags(skill.tags.join(', '));
    setEditContent(skill.content);
    setIsEditing(true);
    setIsCreating(false);
    setIsScaffoldingProject(false);
  };

  const handleStartCreate = () => {
    setEditName('');
    setEditTitle('');
    setEditDesc('');
    setEditTriggers('');
    setEditTags('');
    setEditContent('# Skill Title\n\nInstructions for coding agents...');
    setIsCreating(true);
    setIsEditing(false);
    setIsScaffoldingProject(false);
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editName.trim()) {
      alert('Skill identifier is required');
      return;
    }

    try {
      await saveSkill({
        name: editName.trim(),
        title: editTitle.trim() || editName.trim(),
        description: editDesc.trim(),
        triggerConditions: editTriggers
          .split(',')
          .map((t) => t.trim())
          .filter(Boolean),
        tags: editTags
          .split(',')
          .map((t) => t.trim())
          .filter(Boolean),
        content: editContent,
      });

      setIsEditing(false);
      setIsCreating(false);
      setSelectedSkillName(editName.trim());
      loadSkills();
    } catch (e: any) {
      alert(e.message || 'Failed to save skill');
    }
  };

  const handleDelete = async (name: string) => {
    if (window.confirm(`Delete skill "${name}"?`)) {
      await deleteSkill(name);
      setSelectedSkillName(null);
      loadSkills();
    }
  };

  const handleInjectToActiveProject = async (skillName: string) => {
    try {
      await injectSkill({
        projectPath: activeCwd,
        skillName,
        agentType: 'agy',
      });
      setInjectSuccess(`Injected "${skillName}" into current project!`);
      setTimeout(() => setInjectSuccess(null), 3000);
    } catch (e: any) {
      alert(e.message || 'Failed to inject skill');
    }
  };

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-4xl bg-bg-surface border border-border-muted rounded-xl shadow-modal overflow-hidden flex flex-col h-[80vh] max-h-[700px] font-sans animate-slide-up"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 h-12 border-b border-border-subtle bg-bg-card">
          <div className="flex items-center gap-2">
            <BookOpen className="w-4 h-4 text-accent-emerald" />
            <h3 className="text-xs font-semibold text-fg-primary font-mono">
              Shared Agent Skill Library
            </h3>
          </div>

          <button
            onClick={onClose}
            className="p-1 text-fg-muted hover:text-fg-primary rounded hover:bg-bg-hover transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* 2-Column Master-Detail Layout */}
        <div className="flex-1 flex min-h-0 overflow-hidden">
          {/* Left Column: Skill List */}
          <div className="w-72 border-r border-border-subtle bg-bg-base flex flex-col">
            {/* Search & New */}
            <div className="p-2.5 border-b border-border-subtle space-y-2">
              <div className="relative">
                <Search className="w-3.5 h-3.5 text-fg-dim absolute left-2.5 top-2.5" />
                <input
                  type="text"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="Search skills..."
                  className="w-full pl-8 pr-2.5 py-1.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary placeholder-fg-dim focus:outline-none focus:border-accent-emerald"
                />
              </div>

              <button
                onClick={handleStartCreate}
                className="w-full flex items-center justify-center gap-1 py-1.5 rounded-md bg-accent-emerald/15 hover:bg-accent-emerald/25 border border-accent-emerald/30 text-accent-emerald text-xs font-mono font-medium transition-all"
              >
                <Plus className="w-3.5 h-3.5" />
                <span>Create New Skill</span>
              </button>
            </div>

            {/* List */}
            <div className="flex-1 overflow-y-auto p-1.5 space-y-1">
              {filteredSkills.length === 0 ? (
                <div className="text-center py-8 text-xs text-fg-dim">No skills found</div>
              ) : (
                filteredSkills.map((s) => {
                  const isSelected = !isCreating && activeSkill?.name === s.name;
                  return (
                    <div
                      key={s.name}
                      onClick={() => {
                        setSelectedSkillName(s.name);
                        setIsCreating(false);
                        setIsEditing(false);
                      }}
                      className={`p-2.5 rounded-lg cursor-pointer text-xs transition-all border ${
                        isSelected
                          ? 'bg-bg-hover text-fg-primary border-accent-emerald/40 shadow-sm'
                          : 'bg-bg-card text-fg-secondary border-border-subtle hover:border-border-muted hover:text-fg-primary'
                      }`}
                    >
                      <div className="flex items-center justify-between mb-1">
                        <span className="font-mono font-semibold text-xs truncate">{s.title || s.name}</span>
                        {s.path?.includes('builtin') && (
                          <span className="text-[9px] px-1 py-0.2 rounded bg-bg-surface text-accent-emerald font-mono">
                            Built-in
                          </span>
                        )}
                      </div>
                      <p className="text-[11px] text-fg-muted line-clamp-2">{s.description}</p>
                    </div>
                  );
                })
              )}
            </div>
          </div>

          {/* Right Column: Detail / Form */}
          <div className="flex-1 bg-bg-surface flex flex-col min-h-0 overflow-y-auto">
            {isCreating || isEditing ? (
              <form onSubmit={handleSave} className="p-5 space-y-3 flex-1">
                <span className="text-xs font-mono font-semibold text-fg-primary block">
                  {isCreating ? 'Create New Skill' : `Edit "${editName}"`}
                </span>

                <div className="grid grid-cols-2 gap-3">
                  <div>
                    <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                      Skill ID (kebab-case) *
                    </label>
                    <input
                      type="text"
                      value={editName}
                      onChange={(e) => setEditName(e.target.value)}
                      disabled={isEditing}
                      placeholder="react-testing"
                      className="w-full px-2.5 py-1.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-emerald disabled:opacity-50"
                    />
                  </div>
                  <div>
                    <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                      Display Title
                    </label>
                    <input
                      type="text"
                      value={editTitle}
                      onChange={(e) => setEditTitle(e.target.value)}
                      placeholder="React Testing Best Practices"
                      className="w-full px-2.5 py-1.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-emerald"
                    />
                  </div>
                </div>

                <div>
                  <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                    Description
                  </label>
                  <input
                    type="text"
                    value={editDesc}
                    onChange={(e) => setEditDesc(e.target.value)}
                    placeholder="Provides test suites and testing guidelines..."
                    className="w-full px-2.5 py-1.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-emerald"
                  />
                </div>

                <div>
                  <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                    Trigger Conditions (comma separated)
                  </label>
                  <input
                    type="text"
                    value={editTriggers}
                    onChange={(e) => setEditTriggers(e.target.value)}
                    placeholder="writing tests, vitest, jest"
                    className="w-full px-2.5 py-1.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-emerald"
                  />
                </div>

                <div className="flex-1 flex flex-col min-h-[160px]">
                  <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                    Skill Instruction Content (Markdown)
                  </label>
                  <textarea
                    value={editContent}
                    onChange={(e) => setEditContent(e.target.value)}
                    rows={8}
                    className="flex-1 w-full p-2.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-emerald resize-none"
                  />
                </div>

                <div className="flex justify-end gap-2 pt-2 border-t border-border-subtle">
                  <button
                    type="button"
                    onClick={() => {
                      setIsCreating(false);
                      setIsEditing(false);
                    }}
                    className="px-3 py-1.5 text-xs text-fg-muted hover:text-fg-primary"
                  >
                    Cancel
                  </button>
                  <button
                    type="submit"
                    className="px-4 py-1.5 rounded-md bg-accent-emerald hover:bg-accent-emerald/90 text-[#07090e] font-mono text-xs font-medium"
                  >
                    Save Skill
                  </button>
                </div>
              </form>
            ) : activeSkill ? (
              <div className="p-5 flex flex-col h-full space-y-4">
                {injectSuccess && (
                  <div className="p-2.5 rounded-md bg-accent-emerald/15 border border-accent-emerald/30 text-accent-emerald text-xs font-mono flex items-center gap-2">
                    <Check className="w-4 h-4" />
                    <span>{injectSuccess}</span>
                  </div>
                )}

                {/* Top Action Bar */}
                <div className="flex items-center justify-between border-b border-border-subtle pb-3">
                  <div>
                    <h2 className="text-sm font-bold font-mono text-fg-primary">
                      {activeSkill.title || activeSkill.name}
                    </h2>
                    <span className="text-[11px] text-fg-muted font-mono">{activeSkill.name}</span>
                  </div>

                  <div className="flex items-center gap-1.5">
                    <button
                      onClick={() => handleInjectToActiveProject(activeSkill.name)}
                      className="flex items-center gap-1 px-3 py-1.5 rounded-md bg-accent-emerald/15 hover:bg-accent-emerald/25 border border-accent-emerald/30 text-accent-emerald text-xs font-mono font-medium transition-all shadow-sm"
                    >
                      <Zap className="w-3.5 h-3.5" />
                      <span>Inject to Project</span>
                    </button>

                    <button
                      onClick={() => handleStartEdit(activeSkill)}
                      className="p-1.5 rounded-md text-fg-muted hover:text-fg-primary hover:bg-bg-card transition-colors"
                      title="Edit Skill"
                    >
                      <Edit3 className="w-4 h-4" />
                    </button>

                    {!activeSkill.path?.includes('builtin') && (
                      <button
                        onClick={() => handleDelete(activeSkill.name)}
                        className="p-1.5 rounded-md text-fg-dim hover:text-accent-rose hover:bg-bg-card transition-colors"
                        title="Delete Skill"
                      >
                        <Trash2 className="w-4 h-4" />
                      </button>
                    )}
                  </div>
                </div>

                {/* Description & Tags */}
                <p className="text-xs text-fg-secondary leading-relaxed">{activeSkill.description}</p>

                {activeSkill.triggerConditions && activeSkill.triggerConditions.length > 0 && (
                  <div className="flex items-center gap-1.5 flex-wrap">
                    <span className="text-[10px] text-fg-dim font-mono">Triggers:</span>
                    {activeSkill.triggerConditions.map((tc) => (
                      <span
                        key={tc}
                        className="px-1.5 py-0.5 rounded bg-bg-card border border-border-subtle text-[10px] font-mono text-fg-secondary"
                      >
                        {tc}
                      </span>
                    ))}
                  </div>
                )}

                {/* Content Preview */}
                <div className="flex-1 p-3 bg-bg-base border border-border-subtle rounded-lg overflow-y-auto text-xs font-mono text-fg-primary leading-relaxed select-text whitespace-pre-wrap">
                  {activeSkill.content}
                </div>
              </div>
            ) : (
              <div className="flex items-center justify-center h-full text-xs text-fg-dim">
                Select or create a skill
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
