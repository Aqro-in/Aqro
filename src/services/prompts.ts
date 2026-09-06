import { SavedPrompt } from '../types';

const API_BASE = (typeof window !== 'undefined' && window.location && window.location.protocol === 'file:')
  ? 'http://127.0.0.1:45678/api'
  : '/api';

// ── Prompt Vault API ──

export async function fetchPrompts(): Promise<SavedPrompt[]> {
  const res = await fetch(`${API_BASE}/prompts`);
  const data = await res.json();
  return data.prompts || [];
}

export async function createPrompt(prompt: Omit<SavedPrompt, 'id' | 'createdAt' | 'updatedAt'>): Promise<SavedPrompt> {
  const res = await fetch(`${API_BASE}/prompts`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(prompt),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to create prompt');
  return data.prompt;
}

export async function updatePrompt(id: string, updates: Partial<SavedPrompt>): Promise<SavedPrompt> {
  const res = await fetch(`${API_BASE}/prompts/${id}`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(updates),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to update prompt');
  return data.prompt;
}

export async function deletePrompt(id: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/prompts/${id}`, { method: 'DELETE' });
  const data = await res.json();
  return data.success;
}

export async function importPrompts(prompts: SavedPrompt[]): Promise<{ imported: number }> {
  const res = await fetch(`${API_BASE}/prompts/import`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ prompts }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to import prompts');
  return data;
}

export async function exportPrompts(): Promise<SavedPrompt[]> {
  const res = await fetch(`${API_BASE}/prompts/export`);
  const data = await res.json();
  return data.prompts || [];
}
