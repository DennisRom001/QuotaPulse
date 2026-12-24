import { useMemo, useState } from 'react';
import { History, Refresh } from '@/components/icons';
import CostTrendChart from '@/components/charts/CostTrendChart';
import RecentActivitySlides from '@/components/activity/RecentActivitySlides';
import ProviderLogo from '@/components/providers/ProviderLogo';
import WidgetGauge from '@/components/meters/WidgetGauge';
import ResetCountdown from '@/components/meters/ResetCountdown';
import LimitEta, { forecastFor } from '@/components/meters/LimitEta';
import UsageInsights from '@/components/insights/UsageInsights';
import CacheInsights from '@/components/insights/CacheInsights';
import { useUsageStore } from '@/stores/usageStore';
import UsageBar from '@/components/meters/UsageBar';
import {
  CostEntry,
  AuthState,
  ModelBreakdownEntry,
  ProviderId,
  ProviderStatus,
  RecentActivityEntry,
  TrendData,
  UsageAlert,
  UsageSnapshot,
} from '@/types';
import { getProviderAccessState, providerAccessDotClass } from '@/utils/providerAccess';
import { displayWindows, windowLabel, windowValueLabel } from '@/utils/usageWindows';
import { buildProjectSummaries } from '@/utils/projectActivity';
import { formatUsd } from '@/utils/format';
import { formatWindowPercent, percentTextColor } from '@/utils/percent';

const providerMeta: Record<ProviderId, { name: string; tint: 'claude' | 'codex' | 'antigravity' | 'cursor'; color: string; accent: string }> = {
  claude: { name: 'Claude', tint: 'claude', color: 'var(--qp-chart)', accent: '217 119 87' },
  codex: { name: 'ChatGPT', tint: 'codex', color: 'var(--qp-chart)', accent: '16 163 127' },
  antigravity: { name: 'Gemini', tint: 'antigravity', color: 'var(--qp-chart)', accent: '79 107 237' },
  cursor: { name: 'Cursor', tint: 'cursor', color: 'var(--qp-chart)', accent: '124 140 255' },
};

const severityLabel: Record<UsageAlert['severity'], string> = {
  warning: 'aviso',
  high: 'alto',
  critical: 'crítico',
};

const severityColor: Record<UsageAlert['severity'], string> = {
  warning: 'var(--qp-warn)',
  high: 'var(--qp-warn)',
  critical: 'var(--qp-danger)',
};

const formatTokens = (value: number) => {
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(1)}M`;
  if (value >= 1_000) return `${(value / 1_000).toFixed(1)}K`;
  return String(value);
};

const formatAge = (timestamp: string) => {
  const deltaMs = Date.now() - new Date(timestamp).getTime();
  if (!Number.isFinite(deltaMs) || deltaMs < 0) return 'ahora';
  const minutes = Math.floor(deltaMs / 60_000);
  if (minutes < 1) return 'ahora';
  if (minutes < 60) return `hace ${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `hace ${hours} h`;
  const days = Math.floor(hours / 24);
  return `hace ${days} d`;
};

type ProviderCardProps = {
  snapshot?: UsageSnapshot;
  trend?: TrendData;
  breakdown?: ModelBreakdownEntry[];
  recentActivity?: RecentActivityEntry[];
  allRecentActivity: Record<ProviderId, RecentActivityEntry[]>;
  costHistory: Record<ProviderId, CostEntry[]>;
  alerts?: UsageAlert[];
  status?: ProviderStatus;
  authState?: AuthState;
  onRefresh: () => void;
};

const ProviderCard = ({
  snapshot,
  trend,
  breakdown = [],
  recentActivity = [],
  allRecentActivity,
  costHistory,
  alerts = [],
  status,
  authState,
  onRefresh,
}: ProviderCardProps) => {
  const [showRecent, setShowRecent] = useState(false);
  const access = getProviderAccessState(status, snapshot, authState);

  const providerId = snapshot?.provider;
  const forecasts = useUsageStore((s) => (providerId ? s.forecasts[providerId] : undefined));

  // Build project summaries filtered for this provider
  const providerProjects = useMemo(() => {
    if (!providerId) return [];
    const providerOnlyActivity: Record<ProviderId, RecentActivityEntry[]> = {
      claude: providerId === 'claude' ? allRecentActivity.claude ?? [] : [],
      codex: providerId === 'codex' ? allRecentActivity.codex ?? [] : [],
      antigravity: providerId === 'antigravity' ? allRecentActivity.antigravity ?? [] : [],
      cursor: providerId === 'cursor' ? allRecentActivity.cursor ?? [] : [],
    };
    const providerOnlyCostHistory: Record<ProviderId, CostEntry[]> = {
      claude: providerId === 'claude' ? costHistory.claude ?? [] : [],
      codex: providerId === 'codex' ? costHistory.codex ?? [] : [],
      antigravity: providerId === 'antigravity' ? costHistory.antigravity ?? [] : [],
      cursor: providerId === 'cursor' ? costHistory.cursor ?? [] : [],
    };
    return buildProjectSummaries(providerOnlyActivity, providerOnlyCostHistory, {
      maxProjects: 12,
      maxCommandsPerProject: 4,
    });
  }, [providerId, allRecentActivity, costHistory]);

  // Claude and Codex get exact per-project numbers from their session logs;
  // Antigravity logs no working directory, so it keeps the activity estimate.
  const exactProjects = useUsageStore((s) => (providerId ? s.providerProjectUsage[providerId] : undefined));
  const projectCards = useMemo(() => {
    const activeCutoff = Date.now() - 15 * 60 * 1000;
    if (providerId !== 'antigravity' && exactProjects && exactProjects.length > 0) {
      return exactProjects.slice(0, 12).map((project) => ({
        id: project.project_id,
        label: project.label,
        path: project.path ?? undefined,
        costUsd: project.cost_usd,
        tokens: project.total_tokens,
        models: project.models.map((m) => m.model),
        lastSeen: project.last_ts != null ? new Date(project.last_ts * 1000).toISOString() : undefined,
        count: project.session_count,
        countLabel: project.session_count === 1 ? 'sesión' : 'sesiones',
        isActive: project.last_ts != null && project.last_ts * 1000 > activeCutoff,
      }));
    }
    return providerProjects.map((project) => ({
      id: project.id,
      label: project.label,
      path: project.path,
      costUsd: project.estimated_cost_usd,
      tokens: project.estimated_tokens,
      models: project.models,
      lastSeen: project.latest_timestamp,
      count: project.commands.length,
      countLabel: 'solicitudes',
      isActive: project.commands.some((c) => new Date(c.timestamp).getTime() > activeCutoff),
    }));
  }, [providerId, exactProjects, providerProjects]);

  // Count active sessions (entries in last 15 minutes)
  const activeSessionCount = useMemo(() => {
    if (!providerId) return 0;
    const cutoff = Date.now() - 15 * 60 * 1000;
    const entries = allRecentActivity[providerId] ?? [];
    const activeCwds = new Set<string>();
    for (const e of entries) {
      if (new Date(e.timestamp).getTime() > cutoff && e.cwd) {
        activeCwds.add(e.cwd);
      }
    }
    return activeCwds.size;
  }, [providerId, allRecentActivity]);

  if (!snapshot || !providerId) {
    return (
      <div className="pcard-empty">
        <div className="pcard-empty-label" style={{ color: access.color }}>{access.label}</div>
        <div className="pcard-empty-detail">{access.detail}</div>
      </div>
    );
  }

  const meta = providerMeta[providerId];
  const [primary, secondary] = displayWindows(snapshot);
  const primaryPct = Math.max(0, Math.min(100, primary?.utilization ?? 0));
  const secondaryPct = secondary ? Math.max(0, Math.min(100, secondary.utilization ?? 0)) : undefined;
  const costToday = trend?.points[trend.points.length - 1]?.cost_usd ?? 0;

  return (
    <div
      className="pcard-root"
      style={{ '--widget-accent': meta.accent } as React.CSSProperties}
    >
      {/* Top row: identity + actions */}
      <div className="pcard-top">
        <div className="pcard-identity">
          <ProviderLogo provider={providerId} size={18} />
          <span className="pcard-name">{meta.name}</span>
          <span className={`nav-tab-dot ${providerAccessDotClass(access.health)}`} />
          <span className="pcard-source">{snapshot.source}</span>
          <span
            className="pcard-status-badge"
            style={{ color: access.color, borderColor: access.color }}
            title={access.detail}
          >
            {access.label}
          </span>
          {activeSessionCount > 0 && (
            <span className="pcard-active-badge">
              <span className="pcard-active-dot" />
              {activeSessionCount} {activeSessionCount === 1 ? 'activa' : 'activas'}
            </span>
          )}
        </div>
        <div className="pcard-actions">
          <button
            className="pcard-action-btn"
            onClick={() => setShowRecent((v) => !v)}
            title="Mostrar/ocultar conversaciones recientes"
            style={showRecent ? { borderColor: 'var(--control-border-strong)' } : undefined}
          >
            <History size={13} />
          </button>
          <button className="pcard-action-btn" onClick={onRefresh} title="Actualizar proveedor">
            <Refresh size={13} />
          </button>
        </div>
      </div>

      {/* Main content: two columns */}
      <div className="pcard-body">
        {/* Left column: gauge + usage + projects */}
        <div className="pcard-left">
          <div className="pcard-gauge-section">
            <div className="pcard-gauge-wrap">
              <WidgetGauge provider={providerId} primaryPct={primary ? primaryPct : undefined} secondaryPct={secondary ? secondaryPct : undefined} estimate={primary?.accuracy === 'approximate'} />
            </div>
            <div className="pcard-gauge-legends">
              <div className="pcard-window-compact">
                <span className="pcard-window-label">{windowLabel(primary)}</span>
                <span className="pcard-window-pct" style={{ color: primary && primary.accuracy !== 'approximate' ? percentTextColor(primaryPct) : undefined }}>
                  {primary ? formatWindowPercent(primary) : '—'}
                </span>
                <ResetCountdown resetsAt={primary?.resets_at} className="pcard-reset" />
                <LimitEta forecast={forecastFor(forecasts, primary)} className="pcard-reset" />
              </div>
              {secondary && secondaryPct != null && (
                <div className="pcard-window-compact">
                  <span className="pcard-window-label">{windowLabel(secondary)}</span>
                  <span className="pcard-window-pct" style={{ color: percentTextColor(secondaryPct) }}>
                    {formatWindowPercent(secondary)}
                  </span>
                  <ResetCountdown resetsAt={secondary?.resets_at} className="pcard-reset" />
                  <LimitEta forecast={forecastFor(forecasts, secondary)} className="pcard-reset" />
                </div>
              )}
            </div>
          </div>

          {/* Usage bars */}
          <div className="pcard-usage-panel">
            {primary ? (
              <div className="pcard-usage-row">
                <UsageBar pct={primaryPct} label={windowLabel(primary)} estimate={primary.accuracy === 'approximate'} />
                <span className="pcard-usage-detail">{windowValueLabel(primary)}</span>
                {primary.note && <span className="pcard-usage-note">{primary.note}</span>}
              </div>
            ) : (
              <div className="pcard-usage-row">
                <span className="pcard-usage-note">{snapshot.plan?.note || 'Sin datos de cuota disponibles'}</span>
              </div>
            )}
            {secondary && (
              <div className="pcard-usage-row">
                <UsageBar pct={secondaryPct ?? 0} label={windowLabel(secondary)} estimate={secondary.accuracy === 'approximate'} />
                <span className="pcard-usage-detail">{windowValueLabel(secondary)}</span>
              </div>
            )}
          </div>

          {/* Alerts */}
          {alerts.length > 0 && (
            <div className="pcard-alerts">
              {alerts.map((alert) => (
                <span
                  key={`${alert.window_type}-${alert.threshold_percent}`}
                  className="pcard-alert-chip"
                  style={{ color: severityColor[alert.severity], borderColor: severityColor[alert.severity] }}
                >
                  {alert.window_type} {severityLabel[alert.severity] ?? alert.severity} {alert.utilization.toFixed(0)}%
                </span>
              ))}
            </div>
          )}
        </div>

        {/* Right column: cost chart + models */}
        <div className="pcard-right">
          <div className="pcard-section-panel">
            <div className="pcard-section-head">
              <span className="pcard-section-title">Costo</span>
              <div className="pcard-cost-pills">
                <span className="pcard-cost-chip">Hoy {formatUsd(costToday)}</span>
                <span className="pcard-cost-chip">
                  {trend?.days ?? 30}d {formatUsd(trend?.total_cost_usd ?? 0)}
                </span>
              </div>
            </div>
            <CostTrendChart points={trend?.points ?? []} color={meta.color} compact />
          </div>

          <CacheInsights provider={providerId} refreshKey={breakdown} />

          <UsageInsights breakdown={breakdown} />

          <div className="pcard-section-panel">
            <span className="pcard-section-title">Modelos</span>
            {breakdown.length === 0 ? (
              <span className="pcard-empty-detail" style={{ fontSize: 8, marginTop: 2 }}>Aún no hay datos por modelo.</span>
            ) : (
              <div className="pcard-model-list">
                {breakdown.map((entry) => (
                  <div key={entry.model} className="pcard-model-row">
                    <span className="pcard-model-name">{entry.model}</span>
                    <span className="pcard-model-stat">{formatTokens(entry.input_tokens)}in</span>
                    <span className="pcard-model-stat">{formatTokens(entry.output_tokens)}out</span>
                    <span className="pcard-model-cost">{formatUsd(entry.estimated_cost_usd)}</span>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </div>

      {/* Projects section */}
      <div className="pcard-section-panel pcard-projects-section">
        <div className="pcard-section-head">
          <span className="pcard-section-title">Proyectos</span>
          <span className="pcard-cost-chip">{projectCards.length} proyectos</span>
        </div>
        {projectCards.length === 0 ? (
          <div className="pcard-proj-empty">Aún no se detecta actividad de proyectos para este proveedor.</div>
        ) : (
          <div className="pcard-proj-grid soft-scroll">
            {projectCards.map((project) => (
              <div key={project.id} className="pcard-proj-card">
                <div className="pcard-proj-header">
                  <div className="pcard-proj-title-col">
                    <div className="pcard-proj-title-row">
                      <span className="pcard-proj-title">{project.label}</span>
                      {project.isActive && (
                        <span className="pcard-proj-active-dot" title="Activo en los últimos 15 min" />
                      )}
                    </div>
                    <span className="pcard-proj-path" title={project.path ?? ''}>
                      {project.path ?? 'actividad de sesión'}
                    </span>
                  </div>
                  <span className="pcard-proj-cost">{formatUsd(project.costUsd)}</span>
                </div>

                <div className="pcard-proj-stats">
                  <span className="pcard-proj-stat">
                    <span className="pcard-proj-stat-val">{project.count}</span>
                    <span className="pcard-proj-stat-label">{project.countLabel}</span>
                  </span>
                  <span className="pcard-proj-stat">
                    <span className="pcard-proj-stat-val">{formatTokens(project.tokens)}</span>
                    <span className="pcard-proj-stat-label">tokens</span>
                  </span>
                  <span className="pcard-proj-stat">
                    <span className="pcard-proj-stat-val">{project.models.length}</span>
                    <span className="pcard-proj-stat-label">modelos</span>
                  </span>
                  <span className="pcard-proj-stat">
                    <span className="pcard-proj-stat-val">{project.lastSeen ? formatAge(project.lastSeen) : '—'}</span>
                    <span className="pcard-proj-stat-label">última vez</span>
                  </span>
                </div>

                {project.models.length > 0 && (
                  <div className="pcard-proj-models">
                    {project.models.slice(0, 3).map((model) => (
                      <span key={model} className="pcard-proj-model-chip" title={model}>{model}</span>
                    ))}
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Recent conversations (expandable) */}
      {showRecent && (
        <div className="pcard-section-panel pcard-recent">
          <div className="pcard-section-head">
            <span className="pcard-section-title">Conversaciones recientes</span>
            {breakdown[0] && (
              <span className="pcard-cost-chip" title={`${breakdown[0].model} / ${formatTokens(breakdown[0].total_tokens)} tokens`}>
                {breakdown[0].model} / {formatTokens(breakdown[0].total_tokens)}
              </span>
            )}
          </div>
          <RecentActivitySlides
            entries={recentActivity}
            emptyMessage="Aún no se detectan conversaciones recientes para este proveedor."
            resetKey={providerId}
          />
        </div>
      )}
    </div>
  );
};

export default ProviderCard;
