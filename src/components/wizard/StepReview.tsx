import React from 'react';
import { Rocket, Folder, FileCode2, Bot, Wrench, BookOpen } from 'lucide-react';
import { NewProjectWizardState } from '../../types';

interface StepReviewProps {
  config: NewProjectWizardState;
}

export const StepReview: React.FC<StepReviewProps> = ({ config }) => {
  const fullPath = config.path && config.name ? `${config.path}\\${config.name}` : 'Unknown Path';
  
  const activeAgents = Object.entries(config.agentWindows)
    .filter(([_, count]) => count > 0)
    .map(([agent, count]) => `${agent.toUpperCase()} (${count})`);

  return (
    <div className="space-y-6 animate-fade-in p-6">
      <div className="space-y-2">
        <h2 className="text-lg font-semibold text-fg-primary font-sans flex items-center gap-2">
          <Rocket className="w-5 h-5 text-accent-primary" />
          Ready for Launch
        </h2>
        <p className="text-xs text-fg-secondary font-sans">
          Review your project configuration before creation.
        </p>
      </div>

      <div className="bg-bg-card border border-border-subtle rounded-xl overflow-hidden divide-y divide-border-subtle shadow-sm">
        <div className="p-4 flex gap-4 items-start">
          <Folder className="w-5 h-5 text-accent-primary mt-0.5" />
          <div>
            <div className="text-[11px] text-fg-dim font-sans uppercase tracking-wider mb-1">Project Path</div>
            <div className="text-xs font-mono text-fg-primary break-all">{fullPath}</div>
          </div>
        </div>

        <div className="p-4 flex gap-4 items-start">
          <FileCode2 className="w-5 h-5 text-accent-success mt-0.5" />
          <div>
            <div className="text-[11px] text-fg-dim font-sans uppercase tracking-wider mb-1">Template</div>
            <div className="text-xs font-mono text-fg-primary">{config.template}</div>
          </div>
        </div>

        <div className="p-4 flex gap-4 items-start bg-bg-base/30">
          <Bot className="w-5 h-5 text-accent-primary mt-0.5" />
          <div className="w-full">
            <div className="text-[11px] text-fg-dim font-sans uppercase tracking-wider mb-2">Agent Fleet</div>
            {activeAgents.length > 0 ? (
              <div className="flex flex-wrap gap-2">
                {activeAgents.map(a => (
                  <span key={a} className="px-2 py-1 bg-bg-card border border-border-subtle rounded text-[11px] font-mono text-fg-secondary">
                    {a}
                  </span>
                ))}
              </div>
            ) : (
              <div className="text-xs font-mono text-fg-muted italic">No initial agents configured</div>
            )}
          </div>
        </div>

        <div className="p-4 grid grid-cols-2 gap-4">
          <div className="flex gap-3 items-start">
            <Wrench className="w-4 h-4 text-accent-secondary mt-0.5" />
            <div>
              <div className="text-[11px] text-fg-dim font-sans uppercase tracking-wider mb-1">Skills</div>
              <div className="text-xs font-mono text-fg-primary">
                {config.skills.length > 0 ? `${config.skills.length} attached` : 'None'}
              </div>
            </div>
          </div>
          <div className="flex gap-3 items-start border-l border-border-subtle pl-4">
            <BookOpen className="w-4 h-4 text-accent-primary mt-0.5" />
            <div>
              <div className="text-[11px] text-fg-dim font-sans uppercase tracking-wider mb-1">Prompts</div>
              <div className="text-xs font-mono text-fg-primary">
                {config.attachedPromptIds.length > 0 ? `${config.attachedPromptIds.length} attached` : 'None'}
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
