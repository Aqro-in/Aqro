import React from 'react';
import { Minus, Plus, Bot } from 'lucide-react';

interface AgentStepperProps {
  name: string;
  count: number;
  onChange: (newCount: number) => void;
  isDetected?: boolean;
}

export const AgentStepper: React.FC<AgentStepperProps> = ({ name, count, onChange, isDetected = true }) => {
  return (
    <div className="flex items-center justify-between p-3 bg-bg-card border border-border-subtle rounded-lg hover:border-border-muted transition-colors">
      <div className="flex items-center gap-3">
        <div className="w-8 h-8 rounded bg-bg-base flex items-center justify-center">
          <Bot className={`w-4 h-4 ${isDetected ? 'text-accent-primary' : 'text-fg-muted'}`} />
        </div>
        <div>
          <div className="font-mono text-xs font-semibold text-fg-primary uppercase tracking-wider">{name}</div>
          <div className="text-[10px] text-fg-dim font-mono">
            {isDetected ? 'Detected' : 'Not detected'}
          </div>
        </div>
      </div>
      
      <div className="flex items-center gap-3 bg-bg-base p-1 rounded-md border border-border-subtle">
        <button
          type="button"
          disabled={count <= 0}
          onClick={() => onChange(count - 1)}
          className="w-6 h-6 rounded flex items-center justify-center text-fg-secondary hover:bg-bg-hover hover:text-fg-primary disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
        >
          <Minus className="w-3 h-3" />
        </button>
        <div className="w-4 text-center font-mono text-xs text-accent-primary font-bold">{count}</div>
        <button
          type="button"
          disabled={count >= 5}
          onClick={() => onChange(count + 1)}
          className="w-6 h-6 rounded flex items-center justify-center text-fg-secondary hover:bg-bg-hover hover:text-fg-primary disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
        >
          <Plus className="w-3 h-3" />
        </button>
      </div>
    </div>
  );
};
