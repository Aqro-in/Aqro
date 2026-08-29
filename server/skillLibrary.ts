import fs from 'fs';
import path from 'path';
import os from 'os';
import { execSync } from 'child_process';
import { AgentType, Skill } from './types';

const AQRO_HOME = path.join(os.homedir(), '.aqro');
const SKILLS_DIR = path.join(AQRO_HOME, 'skills');

export class SkillLibrary {
  constructor() {
    this.ensureDirs();
    this.seedDefaultSkills();
  }

  private ensureDirs() {
    if (!fs.existsSync(SKILLS_DIR)) {
      fs.mkdirSync(SKILLS_DIR, { recursive: true });
    }
  }

  private parseSkillMd(rawContent: string, folderName: string): Omit<Skill, 'path' | 'files' | 'updatedAt'> {
    let name = folderName;
    let title = folderName;
    let description = '';
    let triggerConditions: string[] = [];
    let tags: string[] = [];
    let content = rawContent;

    const frontmatterMatch = rawContent.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n([\s\S]*)$/);
    if (frontmatterMatch) {
      const yamlBlock = frontmatterMatch[1];
      content = frontmatterMatch[2].trim();

      const nameMatch = yamlBlock.match(/^name:\s*(.+)$/m);
      if (nameMatch) name = nameMatch[1].trim();

      const descMatch = yamlBlock.match(/^description:\s*(.+)$/m);
      if (descMatch) description = descMatch[1].trim();

      const triggersMatch = yamlBlock.match(/^trigger_conditions:\s*\[(.*?)\]/m) || yamlBlock.match(/^triggers:\s*\[(.*?)\]/m);
      if (triggersMatch) {
        triggerConditions = triggersMatch[1]
          .split(',')
          .map((t) => t.replace(/['"]/g, '').trim())
          .filter(Boolean);
      }

      const tagsMatch = yamlBlock.match(/^tags:\s*\[(.*?)\]/m);
      if (tagsMatch) {
        tags = tagsMatch[1]
          .split(',')
          .map((t) => t.replace(/['"]/g, '').trim())
          .filter(Boolean);
      }
    } else {
      const firstHeading = rawContent.match(/^#\s+(.+)$/m);
      if (firstHeading) {
        title = firstHeading[1].trim();
      }
    }

    return {
      name,
      title: title || name,
      description: description || 'Custom skill for CLI coding agents',
      triggerConditions,
      tags,
      content,
    };
  }

  private buildSkillMd(skill: Partial<Skill>): string {
    const lines: string[] = ['---'];
    lines.push(`name: ${skill.name}`);
    if (skill.description) {
      lines.push(`description: ${skill.description}`);
    }
    if (skill.triggerConditions && skill.triggerConditions.length > 0) {
      lines.push(`trigger_conditions: [${skill.triggerConditions.map((c) => `"${c}"`).join(', ')}]`);
    }
    if (skill.tags && skill.tags.length > 0) {
      lines.push(`tags: [${skill.tags.map((t) => `"${t}"`).join(', ')}]`);
    }
    lines.push('---');
    lines.push('');
    lines.push(skill.content || `# ${skill.name}\n\nDetailed instructions for this skill.`);
    return lines.join('\n');
  }

  private seedDefaultSkills() {
    const starterSkills = [
      {
        name: 'code-reviewer',
        title: 'Architectural & Idiomatic Code Reviewer',
        description: 'Performs deep, multi-pass code reviews focusing on clean architecture, type safety, and edge cases.',
        tags: ['quality', 'architecture', 'review'],
        triggerConditions: ['review PR', 'check code quality', 'refactor analysis'],
        content: `# Code Reviewer Skill

## Persona & Objectives
You are an expert principal software engineer. When reviewing code changes or PR diffs:
1. Check for correct error handling and boundary edge cases.
2. Ensure strict adherence to language idiomatic patterns.
3. Validate performance, memory safety, and concurrency concerns.
4. Flag potential regressions or breaking API changes.

## Output Format
- **Summary**: High-level verdict.
- **Critical Issues**: Must-fix blocking concerns.
- **Suggestions & Improvements**: Non-blocking improvements with concrete code snippets.
`,
      },
      {
        name: 'git-workflow',
        title: 'Git Semantic Commits & Branching Assistant',
        description: 'Guides conventional commit formatting, interactive rebase, and clean branching strategies.',
        tags: ['git', 'vcs', 'workflow'],
        triggerConditions: ['git commit', 'prepare release', 'resolve merge conflict'],
        content: `# Git Workflow & Semantic Commits Skill

## Conventional Commit Standards
Format commit messages strictly following:
\`<type>(<scope>): <short summary>\`

Types:
- \`feat\`: A new feature
- \`fix\`: A bug fix
- \`docs\`: Documentation changes
- \`style\`: Formatting or cosmetic changes
- \`refactor\`: Code change that neither fixes a bug nor adds a feature
- \`perf\`: Performance optimization
- \`test\`: Adding or fixing tests
- \`chore\`: Build tools, dependencies, or auxiliary tasks
`,
      },
      {
        name: 'security-auditor',
        title: 'Security & Secret Leak Auditor',
        description: 'Audits codebases for hardcoded secrets, injection vulnerabilities, and insecure dependencies.',
        tags: ['security', 'audit', 'owasp'],
        triggerConditions: ['security check', 'audit dependencies', 'scan for secrets'],
        content: `# Security Auditor Skill

## Security Checklist
1. Scan for hardcoded API keys, bearer tokens, passwords, and private certificates.
2. Check for SQL Injection, Command Injection, XSS, and SSRF patterns.
3. Verify TLS configuration and safe cryptographic algorithm usage.
4. Ensure CORS, CSP headers, and input sanitization are properly enforced.
`,
      },
      {
        name: 'tdd-assistant',
        title: 'Test-Driven Development (TDD) Assistant',
        description: 'Enforces red-green-refactor cycles, comprehensive unit testing, and test mock design.',
        tags: ['testing', 'tdd', 'unit-tests'],
        triggerConditions: ['write tests', 'implement feature with tdd', 'test coverage'],
        content: `# Test-Driven Development Assistant

## Methodology
1. **Red Phase**: Write failing tests specifying desired behavior before touching implementation.
2. **Green Phase**: Write the minimal code required to pass tests.
3. **Refactor Phase**: Clean up code and abstract common patterns while keeping test suite green.
`,
      },
    ];

    for (const s of starterSkills) {
      const skillFolder = path.join(SKILLS_DIR, s.name);
      const skillFile = path.join(skillFolder, 'SKILL.md');
      if (!fs.existsSync(skillFile)) {
        if (!fs.existsSync(skillFolder)) {
          fs.mkdirSync(skillFolder, { recursive: true });
        }
        const fullMd = this.buildSkillMd(s);
        fs.writeFileSync(skillFile, fullMd, 'utf-8');
      }
    }
  }

  public listSkills(): Skill[] {
    this.ensureDirs();
    const skills: Skill[] = [];

    const entries = fs.readdirSync(SKILLS_DIR, { withFileTypes: true });
    for (const entry of entries) {
      if (entry.isDirectory()) {
        const skillPath = path.join(SKILLS_DIR, entry.name);
        const skillMdPath = path.join(skillPath, 'SKILL.md');

        if (fs.existsSync(skillMdPath)) {
          try {
            const raw = fs.readFileSync(skillMdPath, 'utf-8');
            const stats = fs.statSync(skillMdPath);
            const parsed = this.parseSkillMd(raw, entry.name);

            // List all files in the skill directory
            const allFiles = fs.readdirSync(skillPath);

            skills.push({
              ...parsed,
              path: skillPath,
              files: allFiles,
              updatedAt: stats.mtime.toISOString(),
            });
          } catch (e) {
            console.error(`Failed to read skill ${entry.name}:`, e);
          }
        }
      }
    }

    return skills;
  }

  public getSkill(name: string): Skill | null {
    const skillPath = path.join(SKILLS_DIR, name);
    const skillMdPath = path.join(skillPath, 'SKILL.md');
    if (!fs.existsSync(skillMdPath)) return null;

    const raw = fs.readFileSync(skillMdPath, 'utf-8');
    const stats = fs.statSync(skillMdPath);
    const parsed = this.parseSkillMd(raw, name);
    const allFiles = fs.readdirSync(skillPath);

    return {
      ...parsed,
      path: skillPath,
      files: allFiles,
      updatedAt: stats.mtime.toISOString(),
    };
  }

  public saveSkill(skill: {
    name: string;
    title?: string;
    description: string;
    triggerConditions: string[];
    tags: string[];
    content: string;
  }): Skill {
    const safeName = skill.name.toLowerCase().replace(/[^a-z0-9_-]/g, '-');
    const skillPath = path.join(SKILLS_DIR, safeName);
    if (!fs.existsSync(skillPath)) {
      fs.mkdirSync(skillPath, { recursive: true });
    }

    const skillMdPath = path.join(skillPath, 'SKILL.md');
    const markdown = this.buildSkillMd({
      ...skill,
      name: safeName,
    });

    fs.writeFileSync(skillMdPath, markdown, 'utf-8');
    return this.getSkill(safeName)!;
  }

  public deleteSkill(name: string): boolean {
    const skillPath = path.join(SKILLS_DIR, name);
    if (!fs.existsSync(skillPath)) return false;

    try {
      fs.rmSync(skillPath, { recursive: true, force: true });
      return true;
    } catch (e) {
      console.error(`Failed to delete skill ${name}:`, e);
      return false;
    }
  }

  /**
   * Injects a skill from ~/.aqro/skills/<skillName> into a target project workspace
   * for the specific agent ecosystem.
   */
  public injectSkillToProject(projectPath: string, skillName: string, agentType: AgentType): boolean {
    const skill = this.getSkill(skillName);
    if (!skill || !fs.existsSync(projectPath)) return false;

    let targetDir = '';
    switch (agentType) {
      case 'agy':
        // Antigravity CLI hierarchical discovery: .agents/skills/<name>/SKILL.md
        targetDir = path.join(projectPath, '.agents', 'skills', skillName);
        break;
      case 'claude':
        // Claude Code skills directory: .claude/skills/<name>/SKILL.md
        targetDir = path.join(projectPath, '.claude', 'skills', skillName);
        break;
      case 'opencode':
        targetDir = path.join(projectPath, '.opencode', 'skills', skillName);
        break;
      default:
        targetDir = path.join(projectPath, '.agents', 'skills', skillName);
        break;
    }

    if (!fs.existsSync(targetDir)) {
      fs.mkdirSync(targetDir, { recursive: true });
    }

    // Copy all files from source skill folder to target
    const files = fs.readdirSync(skill.path);
    for (const f of files) {
      const srcFile = path.join(skill.path, f);
      const destFile = path.join(targetDir, f);
      fs.copyFileSync(srcFile, destFile);
    }

    return true;
  }

  /**
   * Scaffolds a new project folder with Git initialization, templates, and pre-configured skills.
   */
  public scaffoldProject(params: {
    targetDir: string;
    projectName: string;
    template?: 'empty' | 'react-vite' | 'node-ts' | 'python-fastapi' | 'nextjs';
    skills: string[];
    defaultAgent: AgentType;
  }): { success: boolean; projectPath: string } {
    const projectPath = path.join(params.targetDir, params.projectName);
    if (!fs.existsSync(projectPath)) {
      fs.mkdirSync(projectPath, { recursive: true });
    }

    const template = params.template || 'empty';

    // Standard .gitignore
    const gitignoreContent = `node_modules\n.env\n.env.local\ndist\nbuild\n*.log\n.DS_Store\n__pycache__\n*.pyc\nvenv/\n.venv/\n`;
    fs.writeFileSync(path.join(projectPath, '.gitignore'), gitignoreContent, 'utf-8');

    // Scaffold according to template
    switch (template) {
      case 'react-vite':
        fs.writeFileSync(
          path.join(projectPath, 'package.json'),
          JSON.stringify(
            {
              name: params.projectName.toLowerCase().replace(/[^a-z0-9-_]/g, '-'),
              version: '0.1.0',
              type: 'module',
              scripts: {
                dev: 'vite',
                build: 'tsc && vite build',
                preview: 'vite preview',
              },
              dependencies: {
                react: '^19.0.0',
                'react-dom': '^19.0.0',
                'lucide-react': '^1.0.0',
              },
              devDependencies: {
                '@types/react': '^19.0.0',
                '@types/react-dom': '^19.0.0',
                '@vitejs/plugin-react': '^4.3.0',
                typescript: '^5.7.0',
                vite: '^6.0.0',
              },
            },
            null,
            2
          ),
          'utf-8'
        );

        fs.mkdirSync(path.join(projectPath, 'src'), { recursive: true });
        fs.writeFileSync(
          path.join(projectPath, 'src', 'App.tsx'),
          `import React from 'react';\n\nexport default function App() {\n  return (\n    <main style={{ padding: '2rem', fontFamily: 'system-ui, sans-serif' }}>\n      <h1>Welcome to ${params.projectName}</h1>\n      <p>Created and orchestrated with Aqro.</p>\n    </main>\n  );\n}\n`,
          'utf-8'
        );
        fs.writeFileSync(
          path.join(projectPath, 'src', 'main.tsx'),
          `import React from 'react';\nimport ReactDOM from 'react-dom/client';\nimport App from './App';\n\nReactDOM.createRoot(document.getElementById('root')!).render(\n  <React.StrictMode>\n    <App />\n  </React.StrictMode>\n);\n`,
          'utf-8'
        );
        fs.writeFileSync(
          path.join(projectPath, 'index.html'),
          `<!DOCTYPE html>\n<html lang="en">\n  <head>\n    <meta charset="UTF-8" />\n    <title>${params.projectName}</title>\n  </head>\n  <body>\n    <div id="root"></div>\n    <script type="module" src="/src/main.tsx"></script>\n  </body>\n</html>\n`,
          'utf-8'
        );
        break;

      case 'node-ts':
        fs.writeFileSync(
          path.join(projectPath, 'package.json'),
          JSON.stringify(
            {
              name: params.projectName.toLowerCase().replace(/[^a-z0-9-_]/g, '-'),
              version: '0.1.0',
              type: 'module',
              scripts: {
                start: 'tsx src/index.ts',
                build: 'tsc',
              },
              devDependencies: {
                '@types/node': '^22.0.0',
                tsx: '^4.19.0',
                typescript: '^5.7.0',
              },
            },
            null,
            2
          ),
          'utf-8'
        );
        fs.mkdirSync(path.join(projectPath, 'src'), { recursive: true });
        fs.writeFileSync(
          path.join(projectPath, 'src', 'index.ts'),
          `console.log('Starting ${params.projectName}...');\n`,
          'utf-8'
        );
        break;

      case 'python-fastapi':
        fs.writeFileSync(
          path.join(projectPath, 'requirements.txt'),
          `fastapi>=0.115.0\nuvicorn>=0.32.0\npydantic>=2.10.0\n`,
          'utf-8'
        );
        fs.writeFileSync(
          path.join(projectPath, 'main.py'),
          `from fastapi import FastAPI\n\napp = FastAPI(title="${params.projectName}")\n\n@app.get("/")\ndef read_root():\n    return {"message": "Welcome to ${params.projectName}", "status": "online"}\n`,
          'utf-8'
        );
        break;

      case 'nextjs':
      case 'empty':
      default:
        break;
    }

    // Initialize git repository
    try {
      execSync('git init', { cwd: projectPath, stdio: 'ignore' });
    } catch (e) {
      console.warn('Git init warning:', e);
    }

    // Create a README.md
    const readmePath = path.join(projectPath, 'README.md');
    if (!fs.existsSync(readmePath)) {
      fs.writeFileSync(
        readmePath,
        `# ${params.projectName}\n\nManaged and orchestrated with [Aqro](https://github.com/aqro-org/aqro).\n\nTemplate: \`${template}\`\n\n## Installed Skills\n${params.skills.length > 0 ? params.skills.map((s) => `- \`${s}\``).join('\n') : '- No initial skills installed.'}\n`,
        'utf-8'
      );
    }

    // Inject selected skills
    for (const skillName of params.skills) {
      this.injectSkillToProject(projectPath, skillName, params.defaultAgent);
    }

    return { success: true, projectPath };
  }
}

export const skillLibrary = new SkillLibrary();
