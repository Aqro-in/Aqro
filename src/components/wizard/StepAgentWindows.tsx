import React, { useEffect, useState } from 'react';
import { AlertCircle } from 'lucide-react';
import { AgentType, NewProjectWizardState } from '../../types';
import { fetchAgents } from '../../services/api';
import { AgentStepper } from './AgentStepper';

interface StepAgentWindowsProps {
  config: NewProjectWizardState;
  updateConfig: (partial: Partial<NewProjectWizardState>) => void;
  totalWindows: number;
}

const AGENT_ORDER: AgentType[] = ['agy', 'claude', 'opencode', 'hermes'];

export const StepAgentWindows: React.FC<StepAgentWindowsProps> = ({ config, updateConfig, totalWindows }) => {
  const [detectedAgents, setDetectedAgents] = useState<Record<string, boolean>>({});
  const [isLoading, setIsLoading] = useState(true);

  useEffect(() => {
    let mounted = true;
    fetchAgents().then((agents) => {
      if (!mounted) return;
      const detected: Record<string, boolean> = {};
      agents.forEach(a => {
        detected[a.id] = a.detected;
      });
      setDetectedAgents(detected);
      setIsLoading(false);
    }).catch(() => {
      if (mounted) setIsLoading(false);
    });
    return () => { mounted = false; };
  }, []);

  const handleCountChange = (agent: AgentType, newCount: number) => {
    updateConfig({
      agentWindows: {
        ...config.agentWindows,
        [agent]: newCount
      }
    });
  };

  return (
    <div className="space-y-6 animate-fade-in p-6 flex flex-col h-full">
      <div className="space-y-2">
        <h2 className="text-lg font-semibold text-fg-primary font-sans">Agent Windows</h2>
        <p className="text-xs text-fg-secondary font-sans">
          Configure how many terminal sessions for each agent to open automatically.
        </p>
      </div>

      <div className="grid grid-cols-1 gap-3 overflow-y-auto pr-2 pb-2">
        {AGENT_ORDER.map(agent => (
          <AgentStepper
            key={agent}
            name={agent}
            count={config.agentWindows[agent] || 0}
            onChange={(count) => handleCountChange(agent, count)}
            isDetected={isLoading ? true : !!detectedAgents[agent]}
          />
        ))}
      </div>

      <div className="mt-auto pt-4 border-t border-border-subtle flex flex-col gap-2">
        <div className="flex items-center justify-between text-xs font-mono">
          <span className="text-fg-secondary">Total Windows:</span>
          <span className={`font-bold ${totalWindows > 6 ? 'text-accent-error' : 'text-accent-primary'}`}>
            {totalWindows}
          </span>
        </div>
        
        {totalWindows > 6 && (
          <div className="flex items-start gap-2 p-3 rounded-lg bg-accent-error/10 border border-accent-error/20 text-accent-error text-xs font-sans">
            <AlertCircle className="w-4 h-4 shrink-0 mt-0.5" />
            <p>Warning: Opening more than 6 agent windows simultaneously may consume excessive system resources and cause UI lag.</p>
          </div>
        )}
      </div>
    </div>
  );
};
