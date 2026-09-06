import React, { useState, useEffect, useMemo } from 'react';
import {
  X,
  BookOpen,
  Plus,
  Trash2,
  Edit3,
  Check,
  Search,
  Tag,
  Zap,
  Download,
  Globe,
  Star,
  Sparkles,
  Layers,
  ExternalLink,
  RefreshCw,
  SlidersHorizontal,
  ArrowDownToLine,
  CheckCircle2,
  Terminal,
  Cpu,
  AlertCircle,
  FileCode,
  Shield,
  HelpCircle,
  Filter,
} from 'lucide-react';
import { Skill, MarketplaceSkill, AgentType, SkillSource } from '../types';
import {
  fetchSkills,
  fetchMarketplaceSkills,
  installMarketplaceSkill,
  importSkillFromUrl,
  saveSkill,
  deleteSkill,
  injectSkill,
} from '../services/api';

interface SkillLibraryModalProps {
  isOpen: boolean;
  onClose: () => void;
  activeCwd: string;
  onSkillsUpdated: () => void;
}

type TabType = 'marketplace' | 'installed' | 'import' | 'create';

export const SkillLibraryModal: React.FC<SkillLibraryModalProps> = ({
  isOpen,
  onClose,
  activeCwd,
  onSkillsUpdated,
}) => {
  const [activeTab, setActiveTab] = useState<TabType>('marketplace');
  const [installedSkills, setInstalledSkills] = useState<Skill[]>([]);
  const [marketplaceSkills, setMarketplaceSkills] = useState<MarketplaceSkill[]>([]);
  const [loading, setLoading] = useState<boolean>(false);
  const [installingId, setInstallingId] = useState<string | null>(null);
  const [injectingName, setInjectingName] = useState<string | null>(null);

  // Filters for Marketplace
  const [marketSearch, setMarketSearch] = useState<string>('');
  const [selectedCategory, setSelectedCategory] = useState<string>('All');
  const [selectedSource, setSelectedSource] = useState<string>('all');

  // Preview / Detail Modal State
  const [previewSkill, setPreviewSkill] = useState<MarketplaceSkill | Skill | null>(null);

  // Installed Tab State
  const [installedSearch, setInstalledSearch] = useState<string>('');
  const [selectedInstalledName, setSelectedInstalledName] = useState<string | null>(null);
  const [isEditingInstalled, setIsEditingInstalled] = useState<boolean>(false);

  // Edit / Create Form State
  const [editName, setEditName] = useState<string>('');
  const [editTitle, setEditTitle] = useState<string>('');
  const [editDesc, setEditDesc] = useState<string>('');
  const [editTriggers, setEditTriggers] = useState<string>('');
  const [editTags, setEditTags] = useState<string>('');
  const [editContent, setEditContent] = useState<string>('');

  // Import from URL State
  const [importUrl, setImportUrl] = useState<string>('');
  const [importLoading, setImportLoading] = useState<boolean>(false);
  const [importError, setImportError] = useState<string | null>(null);

  // Toast / Feedback
  const [notification, setNotification] = useState<{ message: string; type: 'success' | 'error' } | null>(null);

  const showToast = (message: string, type: 'success' | 'error' = 'success') => {
    setNotification({ message, type });
    setTimeout(() => setNotification(null), 3500);
  };

  const loadData = async () => {
    setLoading(true);
    try {
      const [installed, market] = await Promise.all([
        fetchSkills(),
        fetchMarketplaceSkills(),
      ]);
      setInstalledSkills(installed);
      setMarketplaceSkills(market);
      onSkillsUpdated();

      if (installed.length > 0 && !selectedInstalledName) {
        setSelectedInstalledName(installed[0].name);
      }
    } catch (e: any) {
      console.error('Failed to load skills:', e);
      showToast(e.message || 'Failed to load skills', 'error');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (isOpen) {
      loadData();
      setIsEditingInstalled(false);
      setImportError(null);
    }
  }, [isOpen]);

  // Categories list
  const categories = useMemo(() => {
    const set = new Set<string>();
    marketplaceSkills.forEach((s) => {
      if (s.category) set.add(s.category);
    });
    return ['All', ...Array.from(set)];
  }, [marketplaceSkills]);

  // Filtered Marketplace skills
  const filteredMarketplace = useMemo(() => {
    return marketplaceSkills.filter((s) => {
      const matchCat = selectedCategory === 'All' || s.category.toLowerCase() === selectedCategory.toLowerCase();
      const matchSource = selectedSource === 'all' || s.source.toLowerCase() === selectedSource.toLowerCase();
      const q = marketSearch.toLowerCase().trim();
      const matchSearch =
        !q ||
        s.title.toLowerCase().includes(q) ||
        s.name.toLowerCase().includes(q) ||
        s.description.toLowerCase().includes(q) ||
        s.tags.some((t) => t.toLowerCase().includes(q)) ||
        s.triggerConditions.some((tc) => tc.toLowerCase().includes(q));

      return matchCat && matchSource && matchSearch;
    });
  }, [marketplaceSkills, selectedCategory, selectedSource, marketSearch]);

  // Filtered Installed skills
  const filteredInstalled = useMemo(() => {
    return installedSkills.filter((s) => {
      const q = installedSearch.toLowerCase().trim();
      return (
        !q ||
        s.title.toLowerCase().includes(q) ||
        s.name.toLowerCase().includes(q) ||
        s.description.toLowerCase().includes(q) ||
        s.tags.some((t) => t.toLowerCase().includes(q)) ||
        s.triggerConditions.some((tc) => tc.toLowerCase().includes(q))
      );
    });
  }, [installedSkills, installedSearch]);

  const activeInstalledSkill = useMemo(() => {
    return installedSkills.find((s) => s.name === selectedInstalledName) || installedSkills[0] || null;
  }, [installedSkills, selectedInstalledName]);

  // Handle 1-Click Install
  const handleInstallMarketplaceSkill = async (skill: MarketplaceSkill) => {
    setInstallingId(skill.id);
    try {
      await installMarketplaceSkill(skill.id);
      showToast(`Installed "${skill.title}" to ~/.aqro/skills!`);
      await loadData();
    } catch (e: any) {
      showToast(e.message || 'Installation failed', 'error');
    } finally {
      setInstallingId(null);
    }
  };

  // Handle Inject to Project
  const handleInjectToActiveProject = async (skillName: string, agentType: AgentType = 'agy') => {
    setInjectingName(skillName);
    try {
      await injectSkill({
        projectPath: activeCwd,
        skillName,
        agentType,
      });
      showToast(`Injected "${skillName}" into active project (${agentType})!`);
    } catch (e: any) {
      showToast(e.message || 'Failed to inject skill', 'error');
    } finally {
      setInjectingName(null);
    }
  };

  // Handle Import from URL
  const handleImportFromUrl = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!importUrl.trim()) return;

    setImportLoading(true);
    setImportError(null);
    try {
      const imported = await importSkillFromUrl(importUrl.trim());
      showToast(`Successfully imported and installed "${imported.title}"!`);
      setImportUrl('');
      await loadData();
      setActiveTab('installed');
      setSelectedInstalledName(imported.name);
    } catch (e: any) {
      setImportError(e.message || 'Failed to import skill from URL');
    } finally {
      setImportLoading(false);
    }
  };

  // Handle Create / Save Custom Skill
  const handleSaveSkill = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editName.trim()) {
      alert('Skill identifier is required');
      return;
    }

    try {
      const saved = await saveSkill({
        name: editName.trim(),
        title: editTitle.trim() || editName.trim(),
        description: editDesc.trim(),
        triggerConditions: editTriggers
          .split(',')
          .map((t) => t.trim())
          .filter(Boolean),
        tags: editTags
          .split(',')
          .map((t) => t.trim())
          .filter(Boolean),
        content: editContent,
      });

      showToast(`Saved skill "${saved.title}"`);
      await loadData();
      setActiveTab('installed');
      setSelectedInstalledName(saved.name);
      setIsEditingInstalled(false);
    } catch (e: any) {
      alert(e.message || 'Failed to save skill');
    }
  };

  const handleDeleteSkill = async (name: string) => {
    if (window.confirm(`Delete skill "${name}" from ~/.aqro/skills?`)) {
      try {
        await deleteSkill(name);
        showToast(`Deleted skill "${name}"`);
        setSelectedInstalledName(null);
        await loadData();
      } catch (e: any) {
        showToast(e.message || 'Failed to delete skill', 'error');
      }
    }
  };

  const handleStartEdit = (skill: Skill) => {
    setEditName(skill.name);
    setEditTitle(skill.title);
    setEditDesc(skill.description);
    setEditTriggers(skill.triggerConditions.join(', '));
    setEditTags(skill.tags.join(', '));
    setEditContent(skill.content);
    setIsEditingInstalled(true);
  };

  const handleStartCreate = () => {
    setEditName('');
    setEditTitle('');
    setEditDesc('');
    setEditTriggers('');
    setEditTags('');
    setEditContent('# Skill Title\n\nDetailed instructions for the agent...\n\n## Directives\n1. Follow best practices.\n2. Verify outputs.');
    setActiveTab('create');
  };

  if (!isOpen) return null;

  const getSourceBadge = (source?: SkillSource) => {
    switch (source) {
      case 'claude':
        return (
          <span className="px-2 py-0.5 rounded-full bg-accent-secondary/15 text-accent-secondary border border-accent-secondary/30 text-[10px] font-mono flex items-center gap-1 font-semibold">
            <Cpu className="w-3 h-3" />
            <span>Claude Code</span>
          </span>
        );
      case 'agy':
        return (
          <span className="px-2 py-0.5 rounded-full bg-accent-primary/15 text-accent-primary border border-accent-primary/30 text-[10px] font-mono flex items-center gap-1 font-semibold">
            <Terminal className="w-3 h-3" />
            <span>Antigravity</span>
          </span>
        );
      default:
        return (
          <span className="px-2 py-0.5 rounded-full bg-accent-success/15 text-accent-success border border-accent-success/30 text-[10px] font-mono flex items-center gap-1 font-semibold">
            <Globe className="w-3 h-3" />
            <span>Open Source</span>
          </span>
        );
    }
  };

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 backdrop-blur-md p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-5xl bg-[#0c0f17] border border-border-muted rounded-xl shadow-modal overflow-hidden flex flex-col h-[85vh] max-h-[800px] font-sans animate-slide-up relative"
      >
        {/* Top Notification Toast */}
        {notification && (
          <div
            className={`absolute top-3 right-5 z-50 px-3.5 py-2 rounded-lg border text-xs font-mono shadow-lg flex items-center gap-2 transition-all animate-slide-up ${
              notification.type === 'success'
                ? 'bg-accent-success/20 border-accent-success/50 text-accent-success backdrop-blur-md'
                : 'bg-accent-error/20 border-accent-error/50 text-accent-error backdrop-blur-md'
            }`}
          >
            {notification.type === 'success' ? <CheckCircle2 className="w-4 h-4" /> : <AlertCircle className="w-4 h-4" />}
            <span>{notification.message}</span>
          </div>
        )}

        {/* Header with Navigation Tabs */}
        <div className="flex items-center justify-between px-5 h-13 border-b border-border-subtle bg-[#080a10]">
          <div className="flex items-center gap-4">
            <div className="flex items-center gap-2">
              <div className="w-7 h-7 rounded-lg bg-accent-success/15 border border-accent-success/40 flex items-center justify-center text-accent-success">
                <Sparkles className="w-4 h-4" />
              </div>
              <div>
                <h3 className="text-xs font-bold text-fg-primary font-mono tracking-wider">
                  SKILL LIBRARY & HUB
                </h3>
                <span className="text-[10px] text-fg-dim font-mono">
                  1-Click open-source & Claude skills orchestrator
                </span>
              </div>
            </div>

            {/* Main Tabs */}
            <div className="flex items-center gap-1 bg-[#121622] p-1 rounded-lg border border-border-subtle ml-3">
              <button
                onClick={() => setActiveTab('marketplace')}
                className={`flex items-center gap-1.5 px-3 py-1 rounded-md text-xs font-mono transition-all ${
                  activeTab === 'marketplace'
                    ? 'bg-accent-success text-bg-base font-semibold shadow-sm'
                    : 'text-fg-secondary hover:text-fg-primary hover:bg-bg-hover'
                }`}
              >
                <Globe className="w-3.5 h-3.5" />
                <span>Marketplace</span>
                <span
                  className={`text-[10px] px-1.5 py-0.2 rounded-full ${
                    activeTab === 'marketplace' ? 'bg-bg-base/20 text-bg-base' : 'bg-bg-surface text-fg-muted'
                  }`}
                >
                  {marketplaceSkills.length}
                </span>
              </button>

              <button
                onClick={() => setActiveTab('installed')}
                className={`flex items-center gap-1.5 px-3 py-1 rounded-md text-xs font-mono transition-all ${
                  activeTab === 'installed'
                    ? 'bg-accent-success text-bg-base font-semibold shadow-sm'
                    : 'text-fg-secondary hover:text-fg-primary hover:bg-bg-hover'
                }`}
              >
                <BookOpen className="w-3.5 h-3.5" />
                <span>Installed</span>
                <span
                  className={`text-[10px] px-1.5 py-0.2 rounded-full ${
                    activeTab === 'installed' ? 'bg-bg-base/20 text-bg-base' : 'bg-bg-surface text-fg-muted'
                  }`}
                >
                  {installedSkills.length}
                </span>
              </button>

              <button
                onClick={() => setActiveTab('import')}
                className={`flex items-center gap-1.5 px-3 py-1 rounded-md text-xs font-mono transition-all ${
                  activeTab === 'import'
                    ? 'bg-accent-primary text-bg-base font-semibold shadow-sm'
                    : 'text-fg-secondary hover:text-fg-primary hover:bg-bg-hover'
                }`}
              >
                <ArrowDownToLine className="w-3.5 h-3.5" />
                <span>Import URL</span>
              </button>

              <button
                onClick={handleStartCreate}
                className={`flex items-center gap-1.5 px-3 py-1 rounded-md text-xs font-mono transition-all ${
                  activeTab === 'create'
                    ? 'bg-accent-secondary text-white font-semibold shadow-sm'
                    : 'text-fg-secondary hover:text-fg-primary hover:bg-bg-hover'
                }`}
              >
                <Plus className="w-3.5 h-3.5" />
                <span>Create</span>
              </button>
            </div>
          </div>

          <button
            onClick={onClose}
            className="p-1.5 text-fg-muted hover:text-fg-primary rounded-lg hover:bg-bg-hover transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Tab 1: Marketplace & Hub */}
        {activeTab === 'marketplace' && (
          <div className="flex-1 flex flex-col min-h-0 overflow-hidden bg-[#0a0c13]">
            {/* Filter Toolbar */}
            <div className="p-3 border-b border-border-subtle bg-[#0e111a] space-y-2.5">
              <div className="flex items-center gap-3">
                {/* Search */}
                <div className="relative flex-1">
                  <Search className="w-3.5 h-3.5 text-fg-dim absolute left-3 top-2.5" />
                  <input
                    type="text"
                    value={marketSearch}
                    onChange={(e) => setMarketSearch(e.target.value)}
                    placeholder="Search Claude, Antigravity & open-source skills by name, keyword, or trigger..."
                    className="w-full pl-9 pr-3 py-1.5 bg-[#141824] border border-border-subtle rounded-lg text-xs font-mono text-fg-primary placeholder-fg-dim focus:outline-none focus:border-accent-success"
                  />
                  {marketSearch && (
                    <button
                      onClick={() => setMarketSearch('')}
                      className="absolute right-2.5 top-2 text-fg-dim hover:text-fg-primary"
                    >
                      <X className="w-3.5 h-3.5" />
                    </button>
                  )}
                </div>

                {/* Source Filter Pills */}
                <div className="flex items-center gap-1 bg-[#141824] p-1 rounded-lg border border-border-subtle text-xs font-mono">
                  <span className="text-[10px] text-fg-dim px-1.5 flex items-center gap-1">
                    <Filter className="w-3 h-3" />
                    Source:
                  </span>
                  <button
                    onClick={() => setSelectedSource('all')}
                    className={`px-2 py-0.5 rounded text-[11px] transition-all ${
                      selectedSource === 'all'
                        ? 'bg-accent-success/20 text-accent-success border border-accent-success/30 font-semibold'
                        : 'text-fg-muted hover:text-fg-primary'
                    }`}
                  >
                    All
                  </button>
                  <button
                    onClick={() => setSelectedSource('claude')}
                    className={`px-2 py-0.5 rounded text-[11px] transition-all ${
                      selectedSource === 'claude'
                        ? 'bg-accent-secondary/20 text-accent-secondary border border-accent-secondary/30 font-semibold'
                        : 'text-fg-muted hover:text-fg-primary'
                    }`}
                  >
                    Claude
                  </button>
                  <button
                    onClick={() => setSelectedSource('agy')}
                    className={`px-2 py-0.5 rounded text-[11px] transition-all ${
                      selectedSource === 'agy'
                        ? 'bg-accent-primary/20 text-accent-primary border border-accent-primary/30 font-semibold'
                        : 'text-fg-muted hover:text-fg-primary'
                    }`}
                  >
                    Antigravity
                  </button>
                  <button
                    onClick={() => setSelectedSource('opensource')}
                    className={`px-2 py-0.5 rounded text-[11px] transition-all ${
                      selectedSource === 'opensource'
                        ? 'bg-accent-success/20 text-accent-success border border-accent-success/30 font-semibold'
                        : 'text-fg-muted hover:text-fg-primary'
                    }`}
                  >
                    Open Source
                  </button>
                </div>
              </div>

              {/* Category Pills */}
              <div className="flex items-center gap-1.5 overflow-x-auto pb-0.5 scrollbar-none">
                {categories.map((cat) => (
                  <button
                    key={cat}
                    onClick={() => setSelectedCategory(cat)}
                    className={`px-2.5 py-1 rounded-md text-[11px] font-mono whitespace-nowrap transition-all border ${
                      selectedCategory === cat
                        ? 'bg-accent-success text-bg-base border-accent-success font-semibold shadow-sm'
                        : 'bg-[#141824] text-fg-muted border-border-subtle hover:border-border-muted hover:text-fg-primary'
                    }`}
                  >
                    {cat}
                  </button>
                ))}
              </div>
            </div>

            {/* Marketplace Grid */}
            <div className="flex-1 overflow-y-auto p-4">
              {filteredMarketplace.length === 0 ? (
                <div className="flex flex-col items-center justify-center h-64 text-center">
                  <HelpCircle className="w-8 h-8 text-fg-dim mb-2" />
                  <p className="text-xs font-mono text-fg-muted">No skills matched your search criteria.</p>
                  <button
                    onClick={() => {
                      setMarketSearch('');
                      setSelectedCategory('All');
                      setSelectedSource('all');
                    }}
                    className="mt-3 px-3 py-1.5 rounded-md bg-[#141824] border border-border-subtle text-accent-success text-xs font-mono"
                  >
                    Reset Filters
                  </button>
                </div>
              ) : (
                <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-3.5">
                  {filteredMarketplace.map((skill) => {
                    const isInstalled = skill.isInstalled;
                    const isInstalling = installingId === skill.id;
                    const isInjecting = injectingName === skill.name;

                    return (
                      <div
                        key={skill.id}
                        className="p-4 rounded-xl bg-[#0e121d] border border-border-subtle hover:border-border-muted transition-all flex flex-col justify-between group shadow-sm hover:shadow-md"
                      >
                        <div>
                          {/* Card Header */}
                          <div className="flex items-start justify-between gap-2 mb-2">
                            <div className="min-w-0">
                              <h4 className="text-xs font-bold font-mono text-fg-primary truncate group-hover:text-accent-success transition-colors">
                                {skill.title}
                              </h4>
                              <span className="text-[10px] text-fg-dim font-mono">{skill.name}</span>
                            </div>
                            {getSourceBadge(skill.source)}
                          </div>

                          {/* Description */}
                          <p className="text-[11px] text-fg-secondary line-clamp-2 leading-relaxed mb-3">
                            {skill.description}
                          </p>

                          {/* Triggers & Tags */}
                          <div className="space-y-1.5 mb-3">
                            {skill.triggerConditions && skill.triggerConditions.length > 0 && (
                              <div className="flex items-center gap-1 flex-wrap">
                                <span className="text-[9px] text-fg-dim font-mono">Triggers:</span>
                                {skill.triggerConditions.slice(0, 2).map((tc) => (
                                  <span
                                    key={tc}
                                    className="px-1.5 py-0.2 rounded bg-[#161c2c] text-[9px] font-mono text-fg-secondary border border-border-subtle"
                                  >
                                    {tc}
                                  </span>
                                ))}
                                {skill.triggerConditions.length > 2 && (
                                  <span className="text-[9px] text-fg-dim font-mono">
                                    +{skill.triggerConditions.length - 2}
                                  </span>
                                )}
                              </div>
                            )}

                            {/* Tags */}
                            <div className="flex items-center gap-1 flex-wrap">
                              {skill.tags.slice(0, 3).map((t) => (
                                <span
                                  key={t}
                                  className="text-[9px] px-1.5 py-0.2 rounded bg-[#10141f] text-fg-muted font-mono"
                                >
                                  #{t}
                                </span>
                              ))}
                            </div>
                          </div>
                        </div>

                        {/* Card Footer: Metadata & 1-Click Action */}
                        <div className="pt-3 border-t border-border-subtle flex items-center justify-between mt-auto">
                          <div className="flex items-center gap-2 text-[10px] text-fg-dim font-mono">
                            <span className="flex items-center gap-0.5">
                              <Star className="w-3 h-3 text-accent-amber fill-accent-amber/20" />
                              {skill.stars}
                            </span>
                            <span>•</span>
                            <span>v{skill.version}</span>
                          </div>

                          <div className="flex items-center gap-1.5">
                            {/* Preview Button */}
                            <button
                              onClick={() => setPreviewSkill(skill)}
                              className="px-2 py-1 rounded-md bg-[#161b29] hover:bg-[#1f263a] text-fg-muted hover:text-fg-primary text-[11px] font-mono transition-colors"
                              title="View instructions & details"
                            >
                              Preview
                            </button>

                            {/* 1-Click Install Button */}
                            {isInstalled ? (
                              <button
                                onClick={() => handleInjectToActiveProject(skill.name)}
                                disabled={isInjecting}
                                className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-accent-success/15 hover:bg-accent-success/25 border border-accent-success/40 text-accent-success text-[11px] font-mono font-medium transition-all"
                                title="Skill is installed! Click to inject into current workspace"
                              >
                                {isInjecting ? (
                                  <RefreshCw className="w-3 h-3 animate-spin" />
                                ) : (
                                  <Zap className="w-3 h-3" />
                                )}
                                <span>Inject</span>
                              </button>
                            ) : (
                              <button
                                onClick={() => handleInstallMarketplaceSkill(skill)}
                                disabled={isInstalling}
                                className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-accent-success hover:bg-accent-success/90 text-bg-base text-[11px] font-mono font-bold transition-all shadow-sm active:scale-95 disabled:opacity-50"
                              >
                                {isInstalling ? (
                                  <>
                                    <RefreshCw className="w-3 h-3 animate-spin" />
                                    <span>Installing...</span>
                                  </>
                                ) : (
                                  <>
                                    <Download className="w-3 h-3" />
                                    <span>Install</span>
                                  </>
                                )}
                              </button>
                            )}
                          </div>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </div>
        )}

        {/* Tab 2: Installed Skills */}
        {activeTab === 'installed' && (
          <div className="flex-1 flex min-h-0 overflow-hidden">
            {/* Left Column: List */}
            <div className="w-80 border-r border-border-subtle bg-[#0a0c13] flex flex-col">
              {/* Search & Actions */}
              <div className="p-3 border-b border-border-subtle space-y-2 bg-[#0e111a]">
                <div className="relative">
                  <Search className="w-3.5 h-3.5 text-fg-dim absolute left-2.5 top-2.5" />
                  <input
                    type="text"
                    value={installedSearch}
                    onChange={(e) => setInstalledSearch(e.target.value)}
                    placeholder="Search installed skills..."
                    className="w-full pl-8 pr-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary placeholder-fg-dim focus:outline-none focus:border-accent-success"
                  />
                </div>

                <div className="flex items-center justify-between text-[10px] text-fg-dim font-mono px-1">
                  <span>{filteredInstalled.length} Local Skills</span>
                  <span>Stored in ~/.aqro/skills/</span>
                </div>
              </div>

              {/* Skills List */}
              <div className="flex-1 overflow-y-auto p-2 space-y-1.5">
                {filteredInstalled.length === 0 ? (
                  <div className="text-center py-12 text-xs text-fg-dim font-mono">
                    <BookOpen className="w-6 h-6 mx-auto mb-2 opacity-40" />
                    No installed skills found
                  </div>
                ) : (
                  filteredInstalled.map((s) => {
                    const isSelected = activeInstalledSkill?.name === s.name;
                    return (
                      <div
                        key={s.name}
                        onClick={() => {
                          setSelectedInstalledName(s.name);
                          setIsEditingInstalled(false);
                        }}
                        className={`p-3 rounded-lg cursor-pointer text-xs transition-all border ${
                          isSelected
                            ? 'bg-[#151a28] text-fg-primary border-accent-success/40 shadow-sm'
                            : 'bg-[#0e121d] text-fg-secondary border-border-subtle hover:border-border-muted hover:text-fg-primary'
                        }`}
                      >
                        <div className="flex items-center justify-between mb-1">
                          <span className="font-mono font-semibold text-xs truncate">
                            {s.title || s.name}
                          </span>
                          {getSourceBadge(s.source)}
                        </div>
                        <p className="text-[11px] text-fg-muted line-clamp-2 leading-relaxed">
                          {s.description}
                        </p>
                      </div>
                    );
                  })
                )}
              </div>
            </div>

            {/* Right Column: Detail View or Editor */}
            <div className="flex-1 bg-[#0c0f17] flex flex-col min-h-0 overflow-y-auto">
              {isEditingInstalled && activeInstalledSkill ? (
                <form onSubmit={handleSaveSkill} className="p-5 space-y-3.5 flex-1 flex flex-col">
                  <div className="flex items-center justify-between border-b border-border-subtle pb-3">
                    <span className="text-xs font-mono font-bold text-fg-primary">
                      Edit Skill: {activeInstalledSkill.name}
                    </span>
                    <button
                      type="button"
                      onClick={() => setIsEditingInstalled(false)}
                      className="text-xs text-fg-muted hover:text-fg-primary font-mono"
                    >
                      Cancel
                    </button>
                  </div>

                  <div className="grid grid-cols-2 gap-3">
                    <div>
                      <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                        Skill ID
                      </label>
                      <input
                        type="text"
                        value={editName}
                        disabled
                        className="w-full px-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-muted opacity-60"
                      />
                    </div>
                    <div>
                      <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                        Display Title
                      </label>
                      <input
                        type="text"
                        value={editTitle}
                        onChange={(e) => setEditTitle(e.target.value)}
                        className="w-full px-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-success"
                      />
                    </div>
                  </div>

                  <div>
                    <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                      Description
                    </label>
                    <input
                      type="text"
                      value={editDesc}
                      onChange={(e) => setEditDesc(e.target.value)}
                      className="w-full px-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-success"
                    />
                  </div>

                  <div>
                    <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                      Trigger Conditions (comma separated)
                    </label>
                    <input
                      type="text"
                      value={editTriggers}
                      onChange={(e) => setEditTriggers(e.target.value)}
                      className="w-full px-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-success"
                    />
                  </div>

                  <div className="flex-1 flex flex-col min-h-[220px]">
                    <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                      Instructions Markdown Content (SKILL.md)
                    </label>
                    <textarea
                      value={editContent}
                      onChange={(e) => setEditContent(e.target.value)}
                      className="flex-1 w-full p-3 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-success resize-none"
                    />
                  </div>

                  <div className="flex justify-end gap-2 pt-2 border-t border-border-subtle">
                    <button
                      type="button"
                      onClick={() => setIsEditingInstalled(false)}
                      className="px-3 py-1.5 text-xs text-fg-muted hover:text-fg-primary font-mono"
                    >
                      Cancel
                    </button>
                    <button
                      type="submit"
                      className="px-4 py-1.5 rounded-md bg-accent-success text-bg-base font-mono text-xs font-bold"
                    >
                      Save Changes
                    </button>
                  </div>
                </form>
              ) : activeInstalledSkill ? (
                <div className="p-5 flex flex-col h-full space-y-4">
                  {/* Top Action Bar */}
                  <div className="flex items-center justify-between border-b border-border-subtle pb-3">
                    <div>
                      <div className="flex items-center gap-2">
                        <h2 className="text-sm font-bold font-mono text-fg-primary">
                          {activeInstalledSkill.title || activeInstalledSkill.name}
                        </h2>
                        {getSourceBadge(activeInstalledSkill.source)}
                      </div>
                      <span className="text-[11px] text-fg-dim font-mono">
                        ~/.aqro/skills/{activeInstalledSkill.name}/SKILL.md
                      </span>
                    </div>

                    <div className="flex items-center gap-2">
                      <button
                        onClick={() => handleInjectToActiveProject(activeInstalledSkill.name, 'agy')}
                        className="flex items-center gap-1 px-3 py-1.5 rounded-md bg-accent-success/15 hover:bg-accent-success/25 border border-accent-success/40 text-accent-success text-xs font-mono font-medium transition-all shadow-sm"
                        title="Inject into active workspace (.agents/skills/)"
                      >
                        <Zap className="w-3.5 h-3.5" />
                        <span>Inject to Active Project</span>
                      </button>

                      <button
                        onClick={() => handleStartEdit(activeInstalledSkill)}
                        className="p-1.5 rounded-md text-fg-muted hover:text-fg-primary hover:bg-[#141824] transition-colors"
                        title="Edit Skill"
                      >
                        <Edit3 className="w-4 h-4" />
                      </button>

                      <button
                        onClick={() => handleDeleteSkill(activeInstalledSkill.name)}
                        className="p-1.5 rounded-md text-fg-dim hover:text-accent-error hover:bg-[#141824] transition-colors"
                        title="Delete Skill"
                      >
                        <Trash2 className="w-4 h-4" />
                      </button>
                    </div>
                  </div>

                  {/* Description & Triggers */}
                  <p className="text-xs text-fg-secondary leading-relaxed">
                    {activeInstalledSkill.description}
                  </p>

                  {activeInstalledSkill.triggerConditions &&
                    activeInstalledSkill.triggerConditions.length > 0 && (
                      <div className="flex items-center gap-1.5 flex-wrap">
                        <span className="text-[10px] text-fg-dim font-mono">Triggers:</span>
                        {activeInstalledSkill.triggerConditions.map((tc) => (
                          <span
                            key={tc}
                            className="px-2 py-0.5 rounded bg-[#141824] border border-border-subtle text-[10px] font-mono text-fg-secondary"
                          >
                            {tc}
                          </span>
                        ))}
                      </div>
                    )}

                  {/* Instructions Preview */}
                  <div className="flex-1 p-3.5 bg-[#080a10] border border-border-subtle rounded-lg overflow-y-auto text-xs font-mono text-fg-primary leading-relaxed select-text whitespace-pre-wrap">
                    {activeInstalledSkill.content}
                  </div>
                </div>
              ) : (
                <div className="flex flex-col items-center justify-center h-full text-xs text-fg-dim font-mono">
                  Select a skill from the list or browse the Marketplace.
                </div>
              )}
            </div>
          </div>
        )}

        {/* Tab 3: Import from URL / GitHub */}
        {activeTab === 'import' && (
          <div className="flex-1 flex flex-col p-6 bg-[#0a0c13] overflow-y-auto">
            <div className="max-w-2xl mx-auto w-full space-y-5">
              <div className="text-center space-y-1">
                <div className="w-10 h-10 rounded-xl bg-accent-primary/15 border border-accent-primary/40 text-accent-primary flex items-center justify-center mx-auto mb-2">
                  <ArrowDownToLine className="w-5 h-5" />
                </div>
                <h3 className="text-sm font-bold font-mono text-fg-primary">
                  Import Skill from GitHub / Remote Markdown URL
                </h3>
                <p className="text-xs text-fg-muted">
                  Paste any public GitHub repository, Gist, or raw Markdown URL to automatically parse frontmatter and install with 1-click.
                </p>
              </div>

              <form onSubmit={handleImportFromUrl} className="space-y-4">
                <div>
                  <label className="block text-xs font-mono text-fg-secondary mb-1.5">
                    Remote Skill Markdown URL *
                  </label>
                  <div className="relative">
                    <Globe className="w-4 h-4 text-fg-dim absolute left-3 top-3" />
                    <input
                      type="url"
                      value={importUrl}
                      onChange={(e) => setImportUrl(e.target.value)}
                      placeholder="https://raw.githubusercontent.com/owner/repo/main/skills/agent-spec/SKILL.md"
                      className="w-full pl-9 pr-3 py-2 bg-[#121622] border border-border-subtle rounded-lg text-xs font-mono text-fg-primary placeholder-fg-dim focus:outline-none focus:border-accent-primary"
                    />
                  </div>
                </div>

                {importError && (
                  <div className="p-3 rounded-lg bg-accent-error/15 border border-accent-error/40 text-accent-error text-xs font-mono flex items-center gap-2">
                    <AlertCircle className="w-4 h-4 flex-shrink-0" />
                    <span>{importError}</span>
                  </div>
                )}

                <div className="p-3.5 rounded-lg bg-[#0e121d] border border-border-subtle space-y-2">
                  <span className="text-[11px] font-mono font-semibold text-fg-secondary block">
                    Quick Sample Presets:
                  </span>
                  <div className="flex flex-wrap gap-2">
                    <button
                      type="button"
                      onClick={() =>
                        setImportUrl(
                          'https://raw.githubusercontent.com/anthropics/anthropic-quickstarts/main/computer-use-demo/README.md'
                        )
                      }
                      className="px-2.5 py-1 rounded bg-[#161c2c] hover:bg-[#1f263a] text-xs font-mono text-fg-secondary hover:text-fg-primary transition-colors border border-border-subtle"
                    >
                      Claude Tool Use Spec
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        setImportUrl(
                          'https://raw.githubusercontent.com/modelcontextprotocol/servers/main/README.md'
                        )
                      }
                      className="px-2.5 py-1 rounded bg-[#161c2c] hover:bg-[#1f263a] text-xs font-mono text-fg-secondary hover:text-fg-primary transition-colors border border-border-subtle"
                    >
                      MCP Server Registry
                    </button>
                  </div>
                </div>

                <div className="flex justify-end">
                  <button
                    type="submit"
                    disabled={importLoading || !importUrl.trim()}
                    className="flex items-center gap-1.5 px-5 py-2 rounded-lg bg-accent-primary hover:bg-accent-primary/90 text-bg-base font-mono text-xs font-bold transition-all disabled:opacity-50"
                  >
                    {importLoading ? (
                      <>
                        <RefreshCw className="w-4 h-4 animate-spin" />
                        <span>Fetching & Installing...</span>
                      </>
                    ) : (
                      <>
                        <Download className="w-4 h-4" />
                        <span>Fetch & Install Skill</span>
                      </>
                    )}
                  </button>
                </div>
              </form>
            </div>
          </div>
        )}

        {/* Tab 4: Create Custom Skill */}
        {activeTab === 'create' && (
          <form onSubmit={handleSaveSkill} className="flex-1 flex flex-col p-5 bg-[#0c0f17] overflow-y-auto space-y-3.5">
            <span className="text-xs font-mono font-bold text-fg-primary block border-b border-border-subtle pb-2">
              Create New Custom Agent Skill
            </span>

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                  Skill Identifier (kebab-case) *
                </label>
                <input
                  type="text"
                  value={editName}
                  onChange={(e) => setEditName(e.target.value)}
                  placeholder="e.g. react-native-expo"
                  className="w-full px-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-secondary"
                />
              </div>
              <div>
                <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                  Display Title
                </label>
                <input
                  type="text"
                  value={editTitle}
                  onChange={(e) => setEditTitle(e.target.value)}
                  placeholder="e.g. React Native & Expo Specialist"
                  className="w-full px-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-secondary"
                />
              </div>
            </div>

            <div>
              <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                Description
              </label>
              <input
                type="text"
                value={editDesc}
                onChange={(e) => setEditDesc(e.target.value)}
                placeholder="Provides architecture patterns and testing rules for mobile apps..."
                className="w-full px-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-secondary"
              />
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                  Trigger Conditions (comma separated)
                </label>
                <input
                  type="text"
                  value={editTriggers}
                  onChange={(e) => setEditTriggers(e.target.value)}
                  placeholder="expo build, react native, mobile navigation"
                  className="w-full px-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-secondary"
                />
              </div>
              <div>
                <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                  Tags (comma separated)
                </label>
                <input
                  type="text"
                  value={editTags}
                  onChange={(e) => setEditTags(e.target.value)}
                  placeholder="react-native, mobile, expo, ios, android"
                  className="w-full px-2.5 py-1.5 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-secondary"
                />
              </div>
            </div>

            <div className="flex-1 flex flex-col min-h-[220px]">
              <label className="block text-[11px] font-mono text-fg-secondary mb-1">
                Skill Instructions (Markdown)
              </label>
              <textarea
                value={editContent}
                onChange={(e) => setEditContent(e.target.value)}
                rows={10}
                className="flex-1 w-full p-3 bg-[#141824] border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-secondary resize-none"
              />
            </div>

            <div className="flex justify-end gap-2 pt-2 border-t border-border-subtle">
              <button
                type="button"
                onClick={() => setActiveTab('installed')}
                className="px-3 py-1.5 text-xs text-fg-muted hover:text-fg-primary font-mono"
              >
                Cancel
              </button>
              <button
                type="submit"
                className="px-4 py-1.5 rounded-md bg-accent-secondary text-white font-mono text-xs font-bold shadow-sm"
              >
                Create & Save Skill
              </button>
            </div>
          </form>
        )}

        {/* Modal: Full Skill Preview / Detail Overlay */}
        {previewSkill && (
          <div
            onClick={() => setPreviewSkill(null)}
            className="fixed inset-0 z-60 flex items-center justify-center bg-black/80 backdrop-blur-sm p-6 animate-fade-in"
          >
            <div
              onClick={(e) => e.stopPropagation()}
              className="w-full max-w-3xl bg-[#0e121d] border border-border-muted rounded-xl shadow-modal overflow-hidden flex flex-col max-h-[85vh] animate-slide-up"
            >
              {/* Header */}
              <div className="flex items-center justify-between px-5 py-3.5 border-b border-border-subtle bg-[#080a10]">
                <div className="flex items-center gap-2">
                  {getSourceBadge(previewSkill.source)}
                  <h3 className="text-xs font-bold font-mono text-fg-primary">
                    {previewSkill.title}
                  </h3>
                </div>
                <button
                  onClick={() => setPreviewSkill(null)}
                  className="p-1 text-fg-muted hover:text-fg-primary rounded hover:bg-[#161c2c]"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>

              {/* Body */}
              <div className="p-5 space-y-4 overflow-y-auto flex-1 text-xs font-mono">
                <p className="text-fg-secondary leading-relaxed">{previewSkill.description}</p>

                {previewSkill.triggerConditions && previewSkill.triggerConditions.length > 0 && (
                  <div className="flex items-center gap-1.5 flex-wrap">
                    <span className="text-[10px] text-fg-dim">Triggers:</span>
                    {previewSkill.triggerConditions.map((tc) => (
                      <span
                        key={tc}
                        className="px-2 py-0.5 rounded bg-[#161c2c] border border-border-subtle text-[10px] text-fg-secondary"
                      >
                        {tc}
                      </span>
                    ))}
                  </div>
                )}

                <div className="p-4 bg-[#080a10] border border-border-subtle rounded-lg overflow-y-auto max-h-[360px] text-fg-primary leading-relaxed select-text whitespace-pre-wrap">
                  {previewSkill.content}
                </div>
              </div>

              {/* Footer */}
              <div className="px-5 py-3 border-t border-border-subtle bg-[#080a10] flex items-center justify-between">
                <span className="text-[10px] text-fg-dim font-mono">
                  ID: {previewSkill.name}
                </span>

                <div className="flex items-center gap-2">
                  <button
                    onClick={() => setPreviewSkill(null)}
                    className="px-3 py-1.5 rounded-md text-xs font-mono text-fg-muted hover:text-fg-primary"
                  >
                    Close
                  </button>

                  {(previewSkill as MarketplaceSkill).isInstalled ? (
                    <button
                      onClick={() => {
                        handleInjectToActiveProject(previewSkill.name);
                        setPreviewSkill(null);
                      }}
                      className="flex items-center gap-1.5 px-4 py-1.5 rounded-md bg-accent-success text-bg-base font-mono text-xs font-bold"
                    >
                      <Zap className="w-3.5 h-3.5" />
                      <span>Inject to Active Project</span>
                    </button>
                  ) : (
                    <button
                      onClick={async () => {
                        await handleInstallMarketplaceSkill(previewSkill as MarketplaceSkill);
                        setPreviewSkill(null);
                      }}
                      className="flex items-center gap-1.5 px-4 py-1.5 rounded-md bg-accent-success text-bg-base font-mono text-xs font-bold"
                    >
                      <Download className="w-3.5 h-3.5" />
                      <span>Install Skill</span>
                    </button>
                  )}
                </div>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};


