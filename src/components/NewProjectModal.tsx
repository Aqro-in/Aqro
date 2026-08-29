import React, { useState, useEffect } from 'react';
import {
  X,
  FolderPlus,
  Folder,
  Terminal,
  Sparkles,
  Check,
  Layers,
  Code2,
  Cpu,
  FileCode2,
  Box,
} from 'lucide-react';
import { AgentType, Skill } from '../types';
import { scaffoldProject, selectNativeDirectory, fetchSkills } from '../services/api';

interface NewProjectModalProps {
  isOpen: boolean;
  onClose: () => void;
  defaultTargetDir: string;
  onProjectCreated: (projectPath: string, defaultAgent: AgentType, projectName: string) => void;
}

type TemplateType = 'empty' | 'react-vite' | 'node-ts' | 'python-fastapi';

interface TemplateOption {
  id: TemplateType;
  title: string;
  desc: string;
  icon: React.ReactNode;
}

const TEMPLATES: TemplateOption[] = [
  {
    id: 'empty',
    title: 'Empty Project',
    desc: 'Clean directory initialized with Git and .gitignore',
    icon: <Box className="w-4 h-4 text-accent-cyan" />,
  },
  {
    id: 'react-vite',
    title: 'React + Vite + TS',
    desc: 'Modern React 19 single-page app with TypeScript',
    icon: <Code2 className="w-4 h-4 text-accent-cyan" />,
  },
  {
    id: 'node-ts',
    title: 'Node.js + TS',
    desc: 'Backend service with TypeScript and tsx runner',
    icon: <Cpu className="w-4 h-4 text-accent-amber" />,
  },
  {
    id: 'python-fastapi',
    title: 'Python + FastAPI',
    desc: 'FastAPI server with requirements.txt starter',
    icon: <FileCode2 className="w-4 h-4 text-accent-emerald" />,
  },
];

export const NewProjectModal: React.FC<NewProjectModalProps> = ({
  isOpen,
  onClose,
  defaultTargetDir,
  onProjectCreated,
}) => {
  const [projectName, setProjectName] = useState<string>('my-agent-project');
  const [targetDir, setTargetDir] = useState<string>('');
  const [template, setTemplate] = useState<TemplateType>('empty');
  const [selectedAgent, setSelectedAgent] = useState<AgentType>('agy');
  const [availableSkills, setAvailableSkills] = useState<Skill[]>([]);
  const [selectedSkills, setSelectedSkills] = useState<string[]>([]);
  const [isSubmitting, setIsSubmitting] = useState<boolean>(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (isOpen) {
      setError(null);
      setIsSubmitting(false);

      // Default target directory parent folder
      const parentDir = defaultTargetDir
        ? defaultTargetDir.split(/[\\/]/).slice(0, -1).join('/') || defaultTargetDir
        : 'C:\\Projects';
      setTargetDir(parentDir);

      fetchSkills()
        .then((s) => {
          setAvailableSkills(s);
          if (s.length > 0) {
            setSelectedSkills([s[0].name]);
          }
        })
        .catch(() => {});
    }
  }, [isOpen, defaultTargetDir]);

  if (!isOpen) return null;

  const handleBrowseFolder = async () => {
    const chosen = await selectNativeDirectory(targetDir);
    if (chosen) {
      setTargetDir(chosen);
    }
  };

  const handleToggleSkill = (skillName: string) => {
    if (selectedSkills.includes(skillName)) {
      setSelectedSkills(selectedSkills.filter((s) => s !== skillName));
    } else {
      setSelectedSkills([...selectedSkills, skillName]);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);

    const trimmedName = projectName.trim();
    const trimmedDir = targetDir.trim();

    if (!trimmedName) {
      setError('Project name is required');
      return;
    }
    if (!trimmedDir) {
      setError('Parent directory is required');
      return;
    }

    setIsSubmitting(true);
    try {
      const res = await scaffoldProject({
        targetDir: trimmedDir,
        projectName: trimmedName,
        template,
        skills: selectedSkills,
        defaultAgent: selectedAgent,
      });

      if (res.success && res.projectPath) {
        onProjectCreated(res.projectPath, selectedAgent, trimmedName);
        onClose();
      }
    } catch (err: any) {
      setError(err.message || 'Failed to create new project');
    } finally {
      setIsSubmitting(false);
    }
  };

  const computedFullPath = targetDir && projectName
    ? `${targetDir.replace(/[\\/]+$/, '')}/${projectName.trim()}`
    : '';

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-xl bg-bg-surface border border-border-muted rounded-xl shadow-modal overflow-hidden flex flex-col font-sans animate-slide-up max-h-[90vh]"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 h-12 border-b border-border-subtle bg-bg-card">
          <div className="flex items-center gap-2">
            <FolderPlus className="w-4 h-4 text-accent-cyan" />
            <h3 className="text-xs font-semibold text-fg-primary font-mono">
              Create New Project Directory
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
        <form onSubmit={handleSubmit} className="p-5 space-y-4 overflow-y-auto flex-1 text-xs">
          {error && (
            <div className="p-2.5 rounded-md bg-accent-rose/10 border border-accent-rose/30 text-accent-rose text-xs font-mono">
              {error}
            </div>
          )}

          {/* Project Name & Parent Dir */}
          <div className="space-y-3">
            <div>
              <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                Project Name *
              </label>
              <input
                type="text"
                value={projectName}
                onChange={(e) => setProjectName(e.target.value)}
                placeholder="my-new-app"
                className="w-full px-3 py-1.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-cyan transition-colors"
              />
            </div>

            <div>
              <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                Parent Directory Location *
              </label>
              <div className="flex items-center gap-1.5">
                <input
                  type="text"
                  value={targetDir}
                  onChange={(e) => setTargetDir(e.target.value)}
                  placeholder="C:\Users\nambu\Desktop\Projects"
                  className="flex-1 px-3 py-1.5 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-cyan transition-colors"
                />
                <button
                  type="button"
                  onClick={handleBrowseFolder}
                  className="flex items-center gap-1 px-3 py-1.5 rounded-md bg-bg-card hover:bg-bg-hover border border-border-subtle text-fg-secondary hover:text-fg-primary text-xs font-mono transition-colors"
                  title="Browse folder with Windows Explorer"
                >
                  <Folder className="w-3.5 h-3.5 text-accent-cyan" />
                  <span>Browse...</span>
                </button>
              </div>
            </div>

            {computedFullPath && (
              <div className="p-2 rounded bg-bg-base border border-border-subtle text-[11px] font-mono text-fg-muted truncate">
                <span className="text-fg-dim">Target Path: </span>
                <span className="text-accent-cyan">{computedFullPath}</span>
              </div>
            )}
          </div>

          {/* Template Starter Selector */}
          <div className="space-y-1.5">
            <label className="block text-[11px] font-mono text-fg-secondary">
              Starter Template
            </label>
            <div className="grid grid-cols-2 gap-2">
              {TEMPLATES.map((tmpl) => {
                const isSelected = template === tmpl.id;
                return (
                  <div
                    key={tmpl.id}
                    onClick={() => setTemplate(tmpl.id)}
                    className={`flex items-start gap-2.5 p-2.5 rounded-lg border cursor-pointer transition-all ${
                      isSelected
                        ? 'bg-bg-hover border-accent-cyan text-fg-primary shadow-sm'
                        : 'bg-bg-card border-border-subtle text-fg-secondary hover:border-border-muted hover:text-fg-primary'
                    }`}
                  >
                    <div className="p-1 rounded bg-bg-base flex-shrink-0 mt-0.5">
                      {tmpl.icon}
                    </div>
                    <div className="min-w-0">
                      <div className="font-mono text-xs font-medium">{tmpl.title}</div>
                      <div className="text-[10px] text-fg-dim leading-tight">{tmpl.desc}</div>
                    </div>
                  </div>
                );
              })}
            </div>
          </div>

          {/* Initial Agent Selection */}
          <div className="space-y-1.5">
            <label className="block text-[11px] font-mono text-fg-secondary">
              Initial Pair-Programming Agent
            </label>
            <div className="grid grid-cols-4 gap-1.5">
              {(['agy', 'claude', 'opencode', 'hermes'] as AgentType[]).map((agent) => {
                const isSelected = selectedAgent === agent;
                return (
                  <button
                    type="button"
                    key={agent}
                    onClick={() => setSelectedAgent(agent)}
                    className={`py-1.5 px-2 rounded-md border text-xs font-mono font-medium transition-all ${
                      isSelected
                        ? 'bg-accent-cyan/15 border-accent-cyan text-accent-cyan'
                        : 'bg-bg-card border-border-subtle text-fg-secondary hover:text-fg-primary'
                    }`}
                  >
                    {agent.toUpperCase()}
                  </button>
                );
              })}
            </div>
          </div>

          {/* Pre-installed Skills */}
          {availableSkills.length > 0 && (
            <div className="space-y-1.5">
              <label className="block text-[11px] font-mono text-fg-secondary">
                Pre-installed Skills
              </label>
              <div className="flex flex-wrap gap-1.5">
                {availableSkills.map((sk) => {
                  const isChecked = selectedSkills.includes(sk.name);
                  return (
                    <button
                      type="button"
                      key={sk.name}
                      onClick={() => handleToggleSkill(sk.name)}
                      className={`flex items-center gap-1 px-2.5 py-1 rounded-md text-[11px] font-mono border transition-all ${
                        isChecked
                          ? 'bg-accent-emerald/15 border-accent-emerald/40 text-accent-emerald'
                          : 'bg-bg-card border-border-subtle text-fg-muted hover:text-fg-secondary'
                      }`}
                    >
                      {isChecked && <Check className="w-3 h-3 text-accent-emerald" />}
                      <span>{sk.title || sk.name}</span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {/* Footer CTA */}
          <div className="flex items-center justify-end gap-2 pt-3 border-t border-border-subtle">
            <button
              type="button"
              onClick={onClose}
              className="px-3 py-1.5 rounded-md text-fg-muted hover:text-fg-primary text-xs font-mono"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={isSubmitting}
              className="flex items-center gap-1.5 px-4 py-1.5 rounded-md bg-accent-cyan hover:bg-accent-cyan/90 text-[#07090e] font-mono font-semibold text-xs transition-all shadow-sm disabled:opacity-50"
            >
              <FolderPlus className="w-3.5 h-3.5" />
              <span>{isSubmitting ? 'Scaffolding...' : 'Create & Open Project'}</span>
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
