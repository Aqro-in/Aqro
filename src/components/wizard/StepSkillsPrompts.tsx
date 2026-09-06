import React, { useEffect, useState } from 'react';
import { Check, BookOpen, Wrench } from 'lucide-react';
import { NewProjectWizardState, Skill, SavedPrompt } from '../../types';
import { fetchSkills } from '../../services/api';
import { fetchPrompts } from '../../services/prompts';

interface StepSkillsPromptsProps {
  config: NewProjectWizardState;
  updateConfig: (partial: Partial<NewProjectWizardState>) => void;
}

export const StepSkillsPrompts: React.FC<StepSkillsPromptsProps> = ({ config, updateConfig }) => {
  const [availableSkills, setAvailableSkills] = useState<Skill[]>([]);
  const [availablePrompts, setAvailablePrompts] = useState<SavedPrompt[]>([]);

  useEffect(() => {
    fetchSkills().then(setAvailableSkills).catch(() => {});
    fetchPrompts().then(setAvailablePrompts).catch(() => {});
  }, []);

  const toggleSkill = (skillName: string) => {
    const newSkills = config.skills.includes(skillName)
      ? config.skills.filter(s => s !== skillName)
      : [...config.skills, skillName];
    updateConfig({ skills: newSkills });
  };

  const togglePrompt = (promptId: string) => {
    const newPrompts = config.attachedPromptIds.includes(promptId)
      ? config.attachedPromptIds.filter(p => p !== promptId)
      : [...config.attachedPromptIds, promptId];
    updateConfig({ attachedPromptIds: newPrompts });
  };

  return (
    <div className="space-y-6 animate-fade-in p-6 h-full overflow-y-auto">
      <div className="space-y-2">
        <h2 className="text-lg font-semibold text-fg-primary font-sans">Skills & Context</h2>
        <p className="text-xs text-fg-secondary font-sans">
          Pre-install agent skills and attach context prompts to your project workspace.
        </p>
      </div>

      <div className="space-y-4">
        <div className="flex items-center gap-2 pb-2 border-b border-border-subtle">
          <Wrench className="w-4 h-4 text-accent-secondary" />
          <h3 className="text-sm font-semibold text-fg-primary font-mono">Agent Skills</h3>
        </div>
        
        {availableSkills.length === 0 ? (
          <p className="text-xs text-fg-muted font-sans italic p-2 bg-bg-base rounded-md">No skills found in library.</p>
        ) : (
          <div className="flex flex-wrap gap-2">
            {availableSkills.map((sk) => {
              const isSelected = config.skills.includes(sk.name);
              return (
                <button
                  key={sk.name}
                  type="button"
                  onClick={() => toggleSkill(sk.name)}
                  className={`flex items-center gap-1.5 px-3 py-1.5 rounded-full text-[11px] font-mono border transition-all ${
                    isSelected
                      ? 'bg-accent-secondary/20 border-accent-secondary/50 text-accent-secondary shadow-sm'
                      : 'bg-bg-card border-border-subtle text-fg-muted hover:border-border-muted hover:text-fg-secondary'
                  }`}
                >
                  {isSelected && <Check className="w-3 h-3 text-accent-secondary" />}
                  <span>{sk.title || sk.name}</span>
                </button>
              );
            })}
          </div>
        )}
      </div>

      <div className="space-y-4 pt-2">
        <div className="flex items-center gap-2 pb-2 border-b border-border-subtle">
          <BookOpen className="w-4 h-4 text-accent-primary" />
          <h3 className="text-sm font-semibold text-fg-primary font-mono">Vault Prompts</h3>
        </div>
        
        {availablePrompts.length === 0 ? (
          <p className="text-xs text-fg-muted font-sans italic p-2 bg-bg-base rounded-md">No prompts saved in vault.</p>
        ) : (
          <div className="grid gap-2">
            {availablePrompts.map((prompt) => {
              const isSelected = config.attachedPromptIds.includes(prompt.id);
              return (
                <div
                  key={prompt.id}
                  onClick={() => togglePrompt(prompt.id)}
                  className={`flex items-center justify-between p-3 rounded-lg border cursor-pointer transition-all ${
                    isSelected
                      ? 'bg-bg-hover border-accent-primary text-fg-primary'
                      : 'bg-bg-card border-border-subtle text-fg-secondary hover:bg-bg-hover/50 hover:border-border-muted'
                  }`}
                >
                  <div className="flex flex-col gap-1">
                    <span className="text-xs font-mono font-medium">{prompt.title}</span>
                    <span className="text-[10px] text-fg-dim font-sans uppercase tracking-wider">{prompt.category}</span>
                  </div>
                  <div className={`w-5 h-5 rounded-full border flex items-center justify-center transition-colors ${
                    isSelected ? 'bg-accent-primary border-accent-primary' : 'border-border-muted bg-bg-base'
                  }`}>
                    {isSelected && <Check className="w-3 h-3 text-bg-base" />}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
};
