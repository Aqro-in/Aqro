import React, { useEffect } from 'react';
import { X, Loader2, Sparkles } from 'lucide-react';
import { useProjectWizard } from '../../hooks/useProjectWizard';
import { NewProjectWizardState, AgentType } from '../../types';
import { scaffoldProject } from '../../services/api';

import { WizardProgress } from './WizardProgress';
import { StepBasics } from './StepBasics';
import { StepTemplate } from './StepTemplate';
import { StepAgentWindows } from './StepAgentWindows';
import { StepSkillsPrompts } from './StepSkillsPrompts';
import { StepReview } from './StepReview';

interface ProjectWizardProps {
  isOpen: boolean;
  onClose: () => void;
  defaultTargetDir: string;
  onProjectCreated: (projectPath: string, wizardConfig: NewProjectWizardState) => void;
}

export const ProjectWizard: React.FC<ProjectWizardProps> = ({
  isOpen,
  onClose,
  defaultTargetDir,
  onProjectCreated
}) => {
  const wizard = useProjectWizard();
  
  useEffect(() => {
    if (isOpen) {
      wizard.reset();
      const parentDir = defaultTargetDir
        ? defaultTargetDir.split(/[\\/]/).slice(0, -1).join('/') || defaultTargetDir
        : 'C:\\Projects';
      wizard.updateConfig({ path: parentDir });
    }
  }, [isOpen, defaultTargetDir]);

  if (!isOpen) return null;

  const handleCreate = async () => {
    wizard.setError(null);
    const { name, path, template, skills, agentWindows } = wizard.config;

    const trimmedName = name.trim();
    const trimmedDir = path.trim();

    if (!trimmedName || !trimmedDir) {
      wizard.setError('Project name and path are required.');
      return;
    }

    // Determine default agent from those with count > 0 (fallback to agy)
    let defaultAgent: AgentType = 'agy';
    const activeAgents = Object.entries(agentWindows).filter(([_, count]) => count > 0);
    if (activeAgents.length > 0) {
      defaultAgent = activeAgents[0][0] as AgentType;
    }

    wizard.setIsSubmitting(true);
    try {
      const res = await scaffoldProject({
        targetDir: trimmedDir,
        projectName: trimmedName,
        template,
        skills,
        defaultAgent
      });

      if (res.success && res.projectPath) {
        onProjectCreated(res.projectPath, wizard.config);
        onClose();
      }
    } catch (err: any) {
      wizard.setError(err.message || 'Failed to create new project');
    } finally {
      wizard.setIsSubmitting(false);
    }
  };

  const isNextDisabled = wizard.step === 1 && (!wizard.config.name.trim() || !wizard.config.path.trim());

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/80 backdrop-blur-sm p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-3xl bg-bg-surface border border-border-muted rounded-2xl shadow-[0_0_40px_rgba(0,0,0,0.5)] overflow-hidden flex flex-col font-sans animate-scale-in h-[650px] relative"
      >
        <button
          onClick={onClose}
          className="absolute top-4 right-4 p-1.5 text-fg-muted hover:text-fg-primary rounded-lg hover:bg-bg-hover transition-colors z-20"
        >
          <X className="w-5 h-5" />
        </button>

        <div className="bg-bg-card border-b border-border-subtle shrink-0">
          <WizardProgress currentStep={wizard.step} />
        </div>

        <div className="flex-1 overflow-hidden relative">
          {wizard.error && (
            <div className="absolute top-4 left-6 right-6 p-3 rounded-lg bg-accent-error/10 border border-accent-error/30 text-accent-error text-xs font-mono shadow-sm z-10 animate-slide-up">
              {wizard.error}
            </div>
          )}
          
          <div className="h-full overflow-y-auto">
            {wizard.step === 1 && <StepBasics config={wizard.config} updateConfig={wizard.updateConfig} />}
            {wizard.step === 2 && <StepTemplate config={wizard.config} updateConfig={wizard.updateConfig} />}
            {wizard.step === 3 && <StepAgentWindows config={wizard.config} updateConfig={wizard.updateConfig} totalWindows={wizard.totalWindows} />}
            {wizard.step === 4 && <StepSkillsPrompts config={wizard.config} updateConfig={wizard.updateConfig} />}
            {wizard.step === 5 && <StepReview config={wizard.config} />}
          </div>
        </div>

        <div className="p-4 bg-bg-card border-t border-border-subtle shrink-0 flex items-center justify-between">
          <button
            type="button"
            onClick={wizard.prevStep}
            disabled={wizard.step === 1 || wizard.isSubmitting}
            className="px-5 py-2 rounded-lg text-fg-secondary hover:text-fg-primary hover:bg-bg-hover/50 text-xs font-mono font-medium transition-colors disabled:opacity-30 disabled:hover:bg-transparent"
          >
            Back
          </button>
          
          {wizard.step < 5 ? (
            <button
              type="button"
              onClick={wizard.nextStep}
              disabled={isNextDisabled || wizard.isSubmitting}
              className="px-6 py-2 rounded-lg bg-bg-hover text-fg-primary hover:bg-bg-elevated border border-border-subtle text-xs font-mono font-semibold transition-colors disabled:opacity-50"
            >
              Next Step
            </button>
          ) : (
            <button
              type="button"
              onClick={handleCreate}
              disabled={wizard.isSubmitting}
              className="flex items-center gap-2 px-6 py-2 rounded-lg bg-accent-primary hover:bg-[#E5C254] text-bg-base font-semibold text-xs font-mono shadow-[0_0_15px_rgba(212,175,55,0.3)] transition-all disabled:opacity-70"
            >
              {wizard.isSubmitting ? (
                <>
                  <Loader2 className="w-4 h-4 animate-spin" />
                  <span>Creating...</span>
                </>
              ) : (
                <>
                  <Sparkles className="w-4 h-4" />
                  <span>Create & Launch</span>
                </>
              )}
            </button>
          )}
        </div>
      </div>
    </div>
  );
};
