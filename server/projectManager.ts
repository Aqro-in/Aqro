import fs from 'fs';
import path from 'path';
import os from 'os';
import { exec } from 'child_process';
import { Project, AgentType } from './types';

const AQRO_DIR = path.join(os.homedir(), '.aqro');
const PROJECTS_FILE = path.join(AQRO_DIR, 'projects.json');

export class ProjectManager {
  constructor() {
    this.ensureDirs();
    this.seedDefaultProject();
  }

  private ensureDirs() {
    if (!fs.existsSync(AQRO_DIR)) {
      fs.mkdirSync(AQRO_DIR, { recursive: true });
    }
  }

  private seedDefaultProject() {
    const projects = this.readProjects();
    if (projects.length === 0) {
      const defaultCwd = process.cwd();
      const name = path.basename(defaultCwd) || 'aqro';
      const initialProj: Project = {
        id: 'proj_default',
        name,
        path: defaultCwd,
        activeSkills: [],
        defaultAgent: 'agy',
        lastOpened: new Date().toISOString(),
      };
      this.writeProjects([initialProj]);
    }
  }

  private readProjects(): Project[] {
    try {
      this.ensureDirs();
      if (!fs.existsSync(PROJECTS_FILE)) {
        return [];
      }
      const raw = fs.readFileSync(PROJECTS_FILE, 'utf-8');
      const data = JSON.parse(raw);
      return Array.isArray(data) ? data : [];
    } catch (e) {
      console.warn('Failed to read projects.json:', e);
      return [];
    }
  }

  private writeProjects(projects: Project[]) {
    try {
      this.ensureDirs();
      fs.writeFileSync(PROJECTS_FILE, JSON.stringify(projects, null, 2), 'utf-8');
    } catch (e) {
      console.error('Failed to write projects.json:', e);
    }
  }

  public listProjects(): Project[] {
    const projects = this.readProjects();
    return projects.sort(
      (a, b) => new Date(b.lastOpened).getTime() - new Date(a.lastOpened).getTime()
    );
  }

  public registerProject(params: {
    name?: string;
    path: string;
    defaultAgent?: AgentType;
    activeSkills?: string[];
  }): Project {
    const projects = this.readProjects();
    const normalizedPath = path.normalize(params.path).replace(/[\\/]+$/, '');

    // Check if project already registered by path
    const existingIndex = projects.findIndex(
      (p) => path.normalize(p.path).replace(/[\\/]+$/, '').toLowerCase() === normalizedPath.toLowerCase()
    );

    const name = params.name || path.basename(normalizedPath) || 'project';
    const now = new Date().toISOString();

    if (existingIndex >= 0) {
      // Update existing project
      projects[existingIndex] = {
        ...projects[existingIndex],
        name: params.name || projects[existingIndex].name,
        defaultAgent: params.defaultAgent || projects[existingIndex].defaultAgent,
        activeSkills: params.activeSkills || projects[existingIndex].activeSkills,
        lastOpened: now,
      };
      this.writeProjects(projects);
      return projects[existingIndex];
    } else {
      // Create new project entry
      const newProj: Project = {
        id: `proj_${Date.now()}_${Math.random().toString(36).substring(2, 7)}`,
        name,
        path: normalizedPath,
        activeSkills: params.activeSkills || [],
        defaultAgent: params.defaultAgent || 'agy',
        lastOpened: now,
      };
      projects.unshift(newProj);
      this.writeProjects(projects);
      return newProj;
    }
  }

  public updateLastOpened(pathOrId: string): Project | null {
    const projects = this.readProjects();
    const norm = path.normalize(pathOrId).replace(/[\\/]+$/, '').toLowerCase();

    const proj = projects.find(
      (p) => p.id === pathOrId || path.normalize(p.path).replace(/[\\/]+$/, '').toLowerCase() === norm
    );

    if (proj) {
      proj.lastOpened = new Date().toISOString();
      this.writeProjects(projects);
      return proj;
    }
    return null;
  }

  public removeProject(id: string): boolean {
    const projects = this.readProjects();
    const filtered = projects.filter((p) => p.id !== id);
    if (filtered.length !== projects.length) {
      this.writeProjects(filtered);
      return true;
    }
    return false;
  }

  public openInExplorer(targetPath: string): boolean {
    try {
      if (process.platform === 'win32') {
        exec(`explorer.exe "${targetPath}"`);
      } else if (process.platform === 'darwin') {
        exec(`open "${targetPath}"`);
      } else {
        exec(`xdg-open "${targetPath}"`);
      }
      return true;
    } catch (e) {
      console.warn('Failed to open folder in explorer:', e);
      return false;
    }
  }
}

export const projectManager = new ProjectManager();
