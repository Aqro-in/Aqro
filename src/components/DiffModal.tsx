import React from 'react';
import { X, FileText, Plus, Minus, RotateCcw } from 'lucide-react';

interface DiffModalProps {
  isOpen: boolean;
  filePath: string;
  diff: string;
  isStaged: boolean;
  onClose: () => void;
  onStage: () => void;
  onUnstage: () => void;
  onDiscard: () => void;
}

export const DiffModal: React.FC<DiffModalProps> = ({
  isOpen,
  filePath,
  diff,
  isStaged,
  onClose,
  onStage,
  onUnstage,
  onDiscard,
}) => {
  if (!isOpen) return null;

  const diffLines = diff.split('\n');

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="bg-bg-surface border border-border-muted rounded-xl w-full max-w-4xl shadow-modal overflow-hidden flex flex-col max-h-[85vh] animate-slide-up"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-4 h-12 border-b border-border-subtle bg-bg-card">
          <div className="flex items-center gap-2 min-w-0">
            <FileText className="w-4 h-4 text-accent-primary flex-shrink-0" />
            <span className="text-xs font-semibold text-fg-primary font-mono truncate">{filePath}</span>
            <span
              className={`text-[10px] px-1.5 py-0.2 rounded font-mono font-medium ${
                isStaged
                  ? 'bg-accent-success/10 text-accent-success border border-accent-success/30'
                  : 'bg-accent-amber/10 text-accent-amber border border-accent-amber/30'
              }`}
            >
              {isStaged ? 'STAGED' : 'UNSTAGED'}
            </span>
          </div>

          <div className="flex items-center gap-2">
            {isStaged ? (
              <button
                onClick={onUnstage}
                className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-bg-surface hover:bg-bg-hover border border-border-subtle text-accent-amber text-xs font-mono transition-colors"
              >
                <Minus className="w-3.5 h-3.5" />
                <span>Unstage</span>
              </button>
            ) : (
              <>
                <button
                  onClick={onStage}
                  className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-accent-success/15 hover:bg-accent-success/25 border border-accent-success/30 text-accent-success text-xs font-mono transition-colors"
                >
                  <Plus className="w-3.5 h-3.5" />
                  <span>Stage</span>
                </button>
                <button
                  onClick={onDiscard}
                  className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-accent-error/15 hover:bg-accent-error/25 border border-accent-error/30 text-accent-error text-xs font-mono transition-colors"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                  <span>Discard</span>
                </button>
              </>
            )}

            <button
              onClick={onClose}
              className="p-1.5 text-fg-muted hover:text-fg-primary rounded-md hover:bg-bg-hover transition-colors ml-1"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Diff Viewport */}
        <div className="flex-1 p-3 bg-[#08090d] overflow-y-auto font-mono text-[11px] leading-relaxed select-text">
          {diffLines.length === 0 || !diff.trim() ? (
            <div className="text-fg-dim text-center py-12">No diff changes detected for this file.</div>
          ) : (
            diffLines.map((line, index) => {
              let lineClass = 'text-fg-muted';
              let bgClass = '';

              if (line.startsWith('+') && !line.startsWith('+++')) {
                lineClass = 'text-accent-success';
                bgClass = 'bg-accent-success/10 border-l-2 border-accent-success pl-2';
              } else if (line.startsWith('-') && !line.startsWith('---')) {
                lineClass = 'text-accent-error';
                bgClass = 'bg-accent-error/10 border-l-2 border-accent-error pl-2';
              } else if (line.startsWith('@@')) {
                lineClass = 'text-accent-primary font-bold';
                bgClass = 'bg-accent-primary/10 py-0.5 pl-2';
              }

              return (
                <div key={index} className={`whitespace-pre-wrap font-mono py-0.2 ${lineClass} ${bgClass}`}>
                  {line}
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
};
