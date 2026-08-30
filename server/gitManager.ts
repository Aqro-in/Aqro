import { exec } from 'child_process';
import util from 'util';
import path from 'path';
import fs from 'fs';
import { GitCommit, GitFileStatus, GitStatus } from './types';

const execAsync = util.promisify(exec);

export class GitManager {
  private async runGit(cwd: string, args: string[]): Promise<string> {
    try {
      const { stdout } = await execAsync(`git ${args.join(' ')}`, {
        cwd,
        encoding: 'utf-8',
        maxBuffer: 10 * 1024 * 1024,
      });
      return stdout;
    } catch (err: any) {
      if (err.stdout) return err.stdout;
      throw new Error(err.stderr || err.message || 'Git execution error');
    }
  }

  public async getRepoRoot(cwd: string): Promise<string | null> {
    try {
      const out = await this.runGit(cwd, ['rev-parse', '--show-toplevel']);
      return out.trim();
    } catch {
      return null;
    }
  }

  public async getStatus(cwd: string): Promise<GitStatus> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) {
      return {
        branch: 'no-repo',
        ahead: 0,
        behind: 0,
        staged: [],
        unstaged: [],
        untracked: [],
        clean: true,
        repoRoot: null,
      };
    }

    try {
      const output = await this.runGit(repoRoot, ['status', '--porcelain=v2', '--branch']);
      const lines = output.split('\n');

      let branch = 'HEAD';
      let ahead = 0;
      let behind = 0;

      const staged: GitFileStatus[] = [];
      const unstaged: GitFileStatus[] = [];
      const untracked: GitFileStatus[] = [];

      for (const line of lines) {
        if (line.startsWith('# branch.head ')) {
          branch = line.replace('# branch.head ', '').trim();
        } else if (line.startsWith('# branch.ab ')) {
          const match = line.match(/\+(\d+)\s+-(\d+)/);
          if (match) {
            ahead = parseInt(match[1], 10);
            behind = parseInt(match[2], 10);
          }
        } else if (line.startsWith('1 ')) {
          // Ordinary changed entry: 1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>
          const parts = line.split(' ');
          const xy = parts[1]; // X=staged, Y=unstaged
          const filePath = parts.slice(8).join(' ');

          const x = xy[0];
          const y = xy[1];

          if (x !== '.') {
            staged.push({
              path: filePath,
              status: x as any,
              statusText: this.statusToText(x),
              staged: true,
            });
          }

          if (y !== '.') {
            unstaged.push({
              path: filePath,
              status: y as any,
              statusText: this.statusToText(y),
              staged: false,
            });
          }
        } else if (line.startsWith('2 ')) {
          // Renamed / copied entry
          const parts = line.split(' ');
          const xy = parts[1];
          const pathInfo = parts.slice(9).join(' ');
          const [destPath, origPath] = pathInfo.split('\t');

          if (xy[0] !== '.') {
            staged.push({
              path: destPath || pathInfo,
              status: 'R',
              statusText: `Renamed (${origPath || ''})`,
              staged: true,
            });
          }
          if (xy[1] !== '.') {
            unstaged.push({
              path: destPath || pathInfo,
              status: 'R',
              statusText: `Renamed (${origPath || ''})`,
              staged: false,
            });
          }
        } else if (line.startsWith('? ')) {
          const filePath = line.substring(2).trim();
          untracked.push({
            path: filePath,
            status: '?',
            statusText: 'Untracked',
            staged: false,
          });
        } else if (line.startsWith('u ')) {
          const parts = line.split(' ');
          const filePath = parts.slice(10).join(' ');
          unstaged.push({
            path: filePath,
            status: 'U',
            statusText: 'Conflict / Unmerged',
            staged: false,
          });
        }
      }

      const clean = staged.length === 0 && unstaged.length === 0 && untracked.length === 0;

      return {
        branch,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
        clean,
        repoRoot,
      };
    } catch (e: any) {
      console.error('Failed to get git status:', e);
      return {
        branch: 'unknown',
        ahead: 0,
        behind: 0,
        staged: [],
        unstaged: [],
        untracked: [],
        clean: true,
        repoRoot,
      };
    }
  }

  private statusToText(code: string): string {
    switch (code) {
      case 'M':
        return 'Modified';
      case 'A':
        return 'Added';
      case 'D':
        return 'Deleted';
      case 'R':
        return 'Renamed';
      case 'C':
        return 'Copied';
      case 'U':
        return 'Unmerged';
      case '?':
        return 'Untracked';
      default:
        return code;
    }
  }

  public async getLog(cwd: string, limit: number = 30): Promise<GitCommit[]> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return [];

    try {
      const format = '%H%x1f%h%x1f%an%x1f%ar%x1f%s%x1f%d';
      const output = await this.runGit(repoRoot, ['log', `--format="${format}"`, `-n`, `${limit}`]);

      const commits: GitCommit[] = [];
      const lines = output.split('\n').filter(Boolean);

      for (const line of lines) {
        const cleaned = line.replace(/^"/, '').replace(/"$/, '');
        const [hash, shortHash, author, date, message, refs] = cleaned.split('\x1f');
        if (hash && shortHash) {
          commits.push({
            hash: hash.trim(),
            shortHash: shortHash.trim(),
            author: (author || '').trim(),
            date: (date || '').trim(),
            message: (message || '').trim(),
            refs: (refs || '').trim(),
          });
        }
      }

      return commits;
    } catch (e) {
      console.error('Failed to get git log:', e);
      return [];
    }
  }

  public async getDiff(cwd: string, filePath?: string, staged: boolean = false): Promise<string> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return '';

    try {
      const args = ['diff'];
      if (staged) {
        args.push('--cached');
      }
      if (filePath) {
        args.push('--', `"${filePath}"`);
      }

      const diff = await this.runGit(repoRoot, args);
      if (!diff && filePath) {
        // If file is untracked, read raw file
        const fullPath = path.join(repoRoot, filePath);
        if (fs.existsSync(fullPath)) {
          const content = fs.readFileSync(fullPath, 'utf-8');
          return `--- /dev/null\n+++ b/${filePath}\n@@ -0,0 +1,${content.split('\n').length} @@\n${content
            .split('\n')
            .map((l) => `+${l}`)
            .join('\n')}`;
        }
      }
      return diff;
    } catch (e: any) {
      return `Diff error: ${e.message}`;
    }
  }

  public async stageFile(cwd: string, filePath: string): Promise<boolean> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return false;
    await this.runGit(repoRoot, ['add', '--', `"${filePath}"`]);
    return true;
  }

  public async unstageFile(cwd: string, filePath: string): Promise<boolean> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return false;
    await this.runGit(repoRoot, ['reset', 'HEAD', '--', `"${filePath}"`]);
    return true;
  }

  public async stageAll(cwd: string): Promise<boolean> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return false;
    await this.runGit(repoRoot, ['add', '-A']);
    return true;
  }

  public async unstageAll(cwd: string): Promise<boolean> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return false;
    await this.runGit(repoRoot, ['reset']);
    return true;
  }

  public async discardChanges(cwd: string, filePath: string): Promise<boolean> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return false;
    try {
      await this.runGit(repoRoot, ['checkout', '--', `"${filePath}"`]);
    } catch {
      // If untracked file, delete it
      const fullPath = path.join(repoRoot, filePath);
      if (fs.existsSync(fullPath)) {
        fs.unlinkSync(fullPath);
      }
    }
    return true;
  }

  public async commit(cwd: string, message: string): Promise<string> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) throw new Error('Not a git repository');

    const cleanMsg = message.replace(/"/g, '\\"');
    const out = await this.runGit(repoRoot, ['commit', '-m', `"${cleanMsg}"`]);
    return out;
  }

  public async getBranches(cwd: string): Promise<string[]> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return [];

    try {
      const out = await this.runGit(repoRoot, ['branch', '--list']);
      return out
        .split('\n')
        .map((b) => b.replace(/^\*/, '').trim())
        .filter(Boolean);
    } catch {
      return [];
    }
  }

  public async checkoutBranch(cwd: string, branch: string): Promise<boolean> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return false;
    await this.runGit(repoRoot, ['checkout', branch]);
    return true;
  }

  public async push(cwd: string): Promise<string> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) throw new Error('Not a git repository');
    return await this.runGit(repoRoot, ['push']);
  }

  public async pull(cwd: string): Promise<string> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) throw new Error('Not a git repository');
    return await this.runGit(repoRoot, ['pull']);
  }

  public async stash(cwd: string, message?: string): Promise<string> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) throw new Error('Not a git repository');
    const args = ['stash', 'push'];
    if (message) {
      args.push('-m', `"${message.replace(/"/g, '\\"')}"`);
    }
    return await this.runGit(repoRoot, args);
  }

  public async stashPop(cwd: string): Promise<string> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) throw new Error('Not a git repository');
    return await this.runGit(repoRoot, ['stash', 'pop']);
  }

  public async getCommitDiff(cwd: string, hash: string): Promise<string> {
    const repoRoot = await this.getRepoRoot(cwd);
    if (!repoRoot) return '';
    try {
      return await this.runGit(repoRoot, ['show', '--stat', '-p', hash]);
    } catch (e: any) {
      return `Error getting commit diff: ${e.message}`;
    }
  }
}

export const gitManager = new GitManager();
