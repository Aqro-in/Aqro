import React from 'react';
import { Check } from 'lucide-react';

interface WizardProgressProps {
  currentStep: number;
}

const STEPS = [
  { num: 1, label: 'Basics' },
  { num: 2, label: 'Template' },
  { num: 3, label: 'Agents' },
  { num: 4, label: 'Skills & Prompts' },
  { num: 5, label: 'Review' },
];

export const WizardProgress: React.FC<WizardProgressProps> = ({ currentStep }) => {
  return (
    <div className="w-full flex items-center justify-between px-8 py-4">
      {STEPS.map((step, idx) => {
        const isCompleted = currentStep > step.num;
        const isActive = currentStep === step.num;
        
        return (
          <React.Fragment key={step.num}>
            <div className="flex flex-col items-center gap-2 relative z-10">
              <div 
                className={`w-8 h-8 rounded-full flex items-center justify-center text-xs font-mono transition-all duration-300
                  ${isCompleted ? 'bg-accent-success text-bg-base' : 
                    isActive ? 'bg-accent-primary text-bg-base shadow-[0_0_10px_rgba(212,175,55,0.4)]' : 
                    'bg-bg-hover text-fg-muted border border-border-muted'}`}
              >
                {isCompleted ? <Check className="w-4 h-4" /> : step.num}
              </div>
              <span className={`text-[11px] font-mono whitespace-nowrap absolute -bottom-5
                ${isActive ? 'text-accent-primary font-bold' : isCompleted ? 'text-fg-secondary' : 'text-fg-muted'}`}
              >
                {step.label}
              </span>
            </div>
            {idx < STEPS.length - 1 && (
              <div className="flex-1 h-[2px] mx-2 bg-bg-hover relative overflow-hidden">
                <div 
                  className="absolute top-0 left-0 h-full bg-accent-success transition-all duration-500 ease-in-out"
                  style={{ width: isCompleted ? '100%' : '0%' }}
                />
              </div>
            )}
          </React.Fragment>
        );
      })}
    </div>
  );
};
