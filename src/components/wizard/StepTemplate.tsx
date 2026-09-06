import React from 'react';
import { Box, Code2, Cpu, FileCode2 } from 'lucide-react';
import { NewProjectWizardState, TemplateType } from '../../types';

interface StepTemplateProps {
  config: NewProjectWizardState;
  updateConfig: (partial: Partial<NewProjectWizardState>) => void;
}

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
    icon: <Box className="w-5 h-5 text-fg-secondary" />,
  },
  {
    id: 'react-vite',
    title: 'React + Vite + TS',
    desc: 'Modern React 19 single-page app with TypeScript',
    icon: <Code2 className="w-5 h-5 text-accent-primary" />,
  },
  {
    id: 'node-ts',
    title: 'Node.js + TS',
    desc: 'Backend service with TypeScript and tsx runner',
    icon: <Cpu className="w-5 h-5 text-accent-secondary" />,
  },
  {
    id: 'python-fastapi',
    title: 'Python + FastAPI',
    desc: 'FastAPI server with requirements.txt starter',
    icon: <FileCode2 className="w-5 h-5 text-accent-success" />,
  },
];

export const StepTemplate: React.FC<StepTemplateProps> = ({ config, updateConfig }) => {
  return (
    <div className="space-y-6 animate-fade-in p-6">
      <div className="space-y-2">
        <h2 className="text-lg font-semibold text-fg-primary font-sans">Starter Template</h2>
        <p className="text-xs text-fg-secondary font-sans">Choose a foundation for your new project.</p>
      </div>

      <div className="grid grid-cols-2 gap-4">
        {TEMPLATES.map((tmpl) => {
          const isSelected = config.template === tmpl.id;
          return (
            <div
              key={tmpl.id}
              onClick={() => updateConfig({ template: tmpl.id })}
              className={`flex flex-col gap-3 p-4 rounded-xl border-2 cursor-pointer transition-all duration-200 ${
                isSelected
                  ? 'bg-bg-hover border-accent-primary shadow-[0_0_15px_rgba(212,175,55,0.15)]'
                  : 'bg-bg-card border-border-subtle hover:border-border-muted hover:bg-bg-hover/50'
              }`}
            >
              <div className="flex items-center gap-3">
                <div className={`p-2 rounded-lg bg-bg-base ${isSelected ? 'ring-1 ring-accent-primary/30' : ''}`}>
                  {tmpl.icon}
                </div>
                <div className="font-mono text-sm font-semibold text-fg-primary">{tmpl.title}</div>
              </div>
              <p className="text-xs text-fg-muted font-sans leading-relaxed">{tmpl.desc}</p>
            </div>
          );
        })}
      </div>
    </div>
  );
};
