import React from 'react';
import { Folder } from 'lucide-react';
import { NewProjectWizardState } from '../../types';
import { selectNativeDirectory } from '../../services/api';

interface StepBasicsProps {
  config: NewProjectWizardState;
  updateConfig: (partial: Partial<NewProjectWizardState>) => void;
}

export const StepBasics: React.FC<StepBasicsProps> = ({ config, updateConfig }) => {
  const handleBrowseFolder = async () => {
    const chosen = await selectNativeDirectory(config.path);
    if (chosen) {
      updateConfig({ path: chosen });
    }
  };

  const computedFullPath = config.path && config.name
    ? `${config.path.replace(/[\\/]+$/, '')}/${config.name.trim()}`
    : '';

  return (
    <div className="space-y-6 animate-fade-in p-6">
      <div className="space-y-2">
        <h2 className="text-lg font-semibold text-fg-primary font-sans">Project Basics</h2>
        <p className="text-xs text-fg-secondary font-sans">Give your project a name and choose where to save it.</p>
      </div>

      <div className="space-y-4">
        <div>
          <label className="block text-[11px] font-mono text-fg-secondary mb-1.5">
            Project Name *
          </label>
          <input
            type="text"
            value={config.name}
            onChange={(e) => updateConfig({ name: e.target.value })}
            placeholder="my-agent-project"
            className="w-full px-3 py-2 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-primary focus:ring-1 focus:ring-accent-primary/50 transition-all"
            autoFocus
          />
        </div>

        <div>
          <label className="block text-[11px] font-mono text-fg-secondary mb-1.5">
            Parent Directory Location *
          </label>
          <div className="flex items-center gap-2">
            <input
              type="text"
              value={config.path}
              onChange={(e) => updateConfig({ path: e.target.value })}
              placeholder="C:\Projects"
              className="flex-1 px-3 py-2 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-primary focus:ring-1 focus:ring-accent-primary/50 transition-all"
            />
            <button
              type="button"
              onClick={handleBrowseFolder}
              className="flex items-center gap-1.5 px-3 py-2 rounded-md bg-bg-card hover:bg-bg-hover border border-border-subtle text-fg-secondary hover:text-fg-primary text-xs font-mono transition-colors"
            >
              <Folder className="w-4 h-4 text-accent-primary" />
              <span>Browse...</span>
            </button>
          </div>
        </div>

        <div className="h-10 mt-2">
          {computedFullPath && (
            <div className="p-2.5 rounded-md bg-bg-base border border-border-subtle text-[11px] font-mono text-fg-muted truncate animate-fade-in flex items-center gap-2">
              <span className="text-fg-dim shrink-0">Target Path:</span>
              <span className="text-accent-primary truncate">{computedFullPath}</span>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
