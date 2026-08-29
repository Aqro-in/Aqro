import fs from 'fs';
import path from 'path';
import os from 'os';
import { AgentType, Profile } from './types';

const AQRO_HOME = path.join(os.homedir(), '.aqro');
const PROFILES_FILE = path.join(AQRO_HOME, 'profiles.json');
const PROFILES_BASE_DIR = path.join(AQRO_HOME, 'profiles');

export class ProfileManager {
  private profiles: Profile[] = [];

  constructor() {
    this.ensureDirs();
    this.loadProfiles();
  }

  private ensureDirs() {
    if (!fs.existsSync(AQRO_HOME)) {
      fs.mkdirSync(AQRO_HOME, { recursive: true });
    }
    if (!fs.existsSync(PROFILES_BASE_DIR)) {
      fs.mkdirSync(PROFILES_BASE_DIR, { recursive: true });
    }
  }

  private loadProfiles() {
    if (fs.existsSync(PROFILES_FILE)) {
      try {
        const data = fs.readFileSync(PROFILES_FILE, 'utf-8');
        this.profiles = JSON.parse(data);
      } catch (e) {
        console.error('Failed to parse profiles.json, initializing empty:', e);
        this.profiles = [];
      }
    }

    // Seed default Antigravity profiles if empty
    if (this.profiles.length === 0) {
      this.seedDefaultProfiles();
    }
  }

  private seedDefaultProfiles() {
    const defaultProfile = this.createProfileInternal({
      agent: 'agy',
      alias: 'default',
      name: 'Default Workspace Profile',
      description: 'Standard Antigravity account profile',
      env: {},
      isDefault: true,
    });

    const workProfile = this.createProfileInternal({
      agent: 'agy',
      alias: 'work',
      name: 'Work / Enterprise',
      description: 'Isolated credentials for company / work repos',
      env: {},
      isDefault: false,
    });

    const personalProfile = this.createProfileInternal({
      agent: 'agy',
      alias: 'personal',
      name: 'Personal / OSS',
      description: 'Isolated personal account and experimentation',
      env: {},
      isDefault: false,
    });

    this.profiles = [defaultProfile, workProfile, personalProfile];
    this.saveProfiles();
  }

  private saveProfiles() {
    fs.writeFileSync(PROFILES_FILE, JSON.stringify(this.profiles, null, 2), 'utf-8');
  }

  public listProfiles(agent?: AgentType): Profile[] {
    if (agent) {
      return this.profiles.filter((p) => p.agent === agent);
    }
    return [...this.profiles];
  }

  public getProfile(id: string): Profile | undefined {
    return this.profiles.find((p) => p.id === id || p.alias === id);
  }

  public createProfile(params: {
    agent: AgentType;
    alias: string;
    name: string;
    description: string;
    env?: Record<string, string>;
    defaultModel?: string;
    defaultArgs?: string[];
  }): Profile {
    // Sanitize alias
    const safeAlias = params.alias.toLowerCase().replace(/[^a-z0-9_-]/g, '-');
    if (this.profiles.some((p) => p.agent === params.agent && p.alias === safeAlias)) {
      throw new Error(`Profile with alias "${safeAlias}" already exists for ${params.agent}`);
    }

    const profile = this.createProfileInternal({
      agent: params.agent,
      alias: safeAlias,
      name: params.name,
      description: params.description,
      env: params.env || {},
      defaultModel: params.defaultModel,
      defaultArgs: params.defaultArgs,
      isDefault: this.profiles.filter((p) => p.agent === params.agent).length === 0,
    });

    this.profiles.push(profile);
    this.saveProfiles();
    return profile;
  }

  private createProfileInternal(params: {
    agent: AgentType;
    alias: string;
    name: string;
    description: string;
    env: Record<string, string>;
    defaultModel?: string;
    defaultArgs?: string[];
    isDefault: boolean;
  }): Profile {
    const profileDir = path.join(PROFILES_BASE_DIR, params.agent, params.alias);
    if (!fs.existsSync(profileDir)) {
      fs.mkdirSync(profileDir, { recursive: true });
    }

    const now = new Date().toISOString();
    return {
      id: `${params.agent}-${params.alias}-${Date.now()}`,
      agent: params.agent,
      alias: params.alias,
      name: params.name,
      description: params.description,
      storagePath: profileDir,
      env: params.env || {},
      defaultModel: params.defaultModel,
      defaultArgs: params.defaultArgs || [],
      isDefault: params.isDefault,
      createdAt: now,
      updatedAt: now,
    };
  }

  public updateProfile(
    id: string,
    updates: Partial<Pick<Profile, 'name' | 'description' | 'env' | 'defaultModel' | 'defaultArgs' | 'isDefault'>>
  ): Profile {
    const index = this.profiles.findIndex((p) => p.id === id);
    if (index === -1) {
      throw new Error(`Profile not found: ${id}`);
    }

    const current = this.profiles[index];
    const updated: Profile = {
      ...current,
      ...updates,
      updatedAt: new Date().toISOString(),
    };

    if (updates.isDefault) {
      this.profiles.forEach((p) => {
        if (p.agent === current.agent && p.id !== id) {
          p.isDefault = false;
        }
      });
    }

    this.profiles[index] = updated;
    this.saveProfiles();
    return updated;
  }

  public deleteProfile(id: string): boolean {
    const index = this.profiles.findIndex((p) => p.id === id);
    if (index === -1) return false;

    const profile = this.profiles[index];
    this.profiles.splice(index, 1);
    this.saveProfiles();

    // Optionally cleanup profile directory
    try {
      if (fs.existsSync(profile.storagePath)) {
        fs.rmSync(profile.storagePath, { recursive: true, force: true });
      }
    } catch (e) {
      console.error(`Failed to clean up storage path for profile ${id}:`, e);
    }

    return true;
  }

  /**
   * Generates the isolated environment variables for spawning an agent session.
   * Phase 0 Discovery verified that scoping USERPROFILE (Windows) and HOME (Windows/POSIX)
   * isolates ~/.gemini/ and credentials completely under ~/.aqro/profiles/<agent>/<alias>/
   */
  public getScopedEnvironment(profileId?: string): Record<string, string> {
    const baseEnv = { ...process.env } as Record<string, string>;

    if (!profileId) {
      return baseEnv;
    }

    const profile = this.getProfile(profileId);
    if (!profile) {
      return baseEnv;
    }

    const storagePath = profile.storagePath;

    // Ensure the profile directory exists
    if (!fs.existsSync(storagePath)) {
      fs.mkdirSync(storagePath, { recursive: true });
    }

    const scopedEnv: Record<string, string> = {
      ...baseEnv,
      USERPROFILE: storagePath,
      HOME: storagePath,
      AQRO_PROFILE: profile.alias,
      AQRO_AGENT: profile.agent,
      ...profile.env,
    };

    return scopedEnv;
  }
}

export const profileManager = new ProfileManager();
