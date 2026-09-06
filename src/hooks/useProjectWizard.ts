import { useState, useCallback } from 'react';
import { NewProjectWizardState, TemplateType, AgentType } from '../types';

const INITIAL_STATE: NewProjectWizardState = {
  name: 'my-agent-project',
  path: '',
  template: 'empty' as TemplateType,
  agentWindows: { agy: 1, claude: 0, opencode: 0, hermes: 0 } as Record<AgentType, number>,
  skills: [],
  attachedPromptIds: [],
};

export function useProjectWizard() {
  const [step, setStep] = useState(1);
  const [config, setConfig] = useState<NewProjectWizardState>({ ...INITIAL_STATE });
  const [isSubmitting, setIsSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const nextStep = useCallback(() => setStep((s) => Math.min(s + 1, 5)), []);
  const prevStep = useCallback(() => setStep((s) => Math.max(s - 1, 1)), []);
  const goToStep = useCallback((s: number) => setStep(Math.max(1, Math.min(5, s))), []);
  
  const updateConfig = useCallback((partial: Partial<NewProjectWizardState>) => {
    setConfig((c) => ({ ...c, ...partial }));
  }, []);

  const reset = useCallback(() => {
    setStep(1);
    setConfig({ ...INITIAL_STATE });
    setIsSubmitting(false);
    setError(null);
  }, []);

  const totalWindows = Object.values(config.agentWindows).reduce((sum, n) => sum + n, 0);

  return {
    step, config, isSubmitting, error, totalWindows,
    nextStep, prevStep, goToStep, updateConfig, reset,
    setIsSubmitting, setError,
  };
}
