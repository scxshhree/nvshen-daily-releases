export interface TaskSpec { key: string; name: string; category: string; description: string; selectedByDefault: boolean }
export interface AccountSummary { id: string; account: string; channel: string; note: string; role: string | null; server: string | null }
export interface CoreStatus { version: string; transport: string; sendProtocols: number; receiveProtocols: number; tasks: number; executableTasks: number; executableTaskKeys: string[]; codecVerified: boolean; manualDaily?: boolean; dailyPlus?: boolean; gemShortcut?: boolean; gemAutoOccupy?: boolean }
export interface RunRecord { id: number; time: string; name: string; state: 'success' | 'warning' | 'error' | 'info'; detail: string }
export interface ManualDailyHistoryStep {
  task: string
  phase: 'started' | 'completed' | 'deferred' | 'pending' | 'skipped' | 'failed'; detail: string
}
export interface ManualDailyStep extends ManualDailyHistoryStep {
  rid: number; serverId: string; roleName: string
}
export type Page = 'overview' | 'accounts' | 'tasks' | 'dailyDungeon' | 'weeklyActivities' | 'gemOccupation' | 'activities' | 'formation' | 'refine' | 'schedule' | 'profile' | 'care' | 'history' | 'settings'
export interface MigrationStatus { busy: boolean; paused: boolean; restartRequired: boolean; error: string | null }
export type Channel = 'gjx' | 'h365' | 'lsj' | 'jgg' | 'gk' | 'erolabs' | 'jsgame' | 'g18' | 'xigu'
export interface RoleSummary { rid: number; serverId: string; name: string; level: number }
export interface LoginSnapshot { generation: number; phase: string; roles: RoleSummary[]; discoveryComplete: boolean; failedServers: string[]; selected: RoleSummary | null; assets: Record<string, number> | null; connected: boolean; account?: string | null; channel?: Channel | null; autoReconnect?: boolean; activityEpoch?: number; inventoryEpoch?:number; recovery?: { attempts: number; paused: boolean; error: string; epoch: number } }
export interface AccountBinding { rid: number; serverId: string; name: string }
export interface SavedAccount { id: string; account: string; channel: Channel; note: string; enabled: boolean; primaryRole: AccountBinding | null; hasPassword: boolean }
export interface AccountStoreSnapshot { revision: string | null; accounts: SavedAccount[] }
export interface AccountRoleCache { id: string; revision: string | null; state: 'missing' | 'cached' | 'invalid'; roles: (AccountBinding & { level: number | null })[] }
export interface ResourceSnapshot { role: RoleSummary; generation: number; observedAt: string; serverTime: number; sequence: number; querySequence: number; source: 'sessionPush'; kind: 'queried'; fields: { key: string; label: string; value: number }[] }
export type ActivityDetailRoute = 'general'|'festival'|'exchange'|'elite'|'rebate'|'theme'|'battlePass'|'mythGift'|'firstGift'|'honorGift'|'monday'|'growthGift'|'starup'|'diy'|'fruit'|'pyramid'|'composite'|'ailiTrial'|'treasureDial'|'unavailable'
export interface ActivityEntry { bid: number; campId: number; panelType: number; cliType: number; title: string; subtitle: string; rule: string; timeLabel: string; rewardTitle?:string; endsAt: number | null; remainingSeconds: number; claimable: number; detailRoute?:ActivityDetailRoute }
export type ActivityCadence = 'weekly'|'biweekly'|'daily'|'permanent'|'other'
export interface ActivityDiscoveryChange { capturedAt: number; first: boolean; added: string[]; removed: string[]; changed: string[] }
export interface ActivitySnapshot {
  role: RoleSummary; generation: number; epoch: number; observedAt: string; serverTime: number; activities: ActivityEntry[]
  cadenceByBid?: Record<number,ActivityCadence>; discovery?: ActivityDiscoveryChange & { history: ActivityDiscoveryChange[]; delay: number }
  discoveryError?: string
}
export interface ActivityDetailSnapshot {
  role:RoleSummary;generation:number;epoch:number;event:ActivityEntry;serverTime:number;expiresAt:number|null;cacheAgeSeconds:number
  observedAt:string;route:ActivityDetailRoute;finish:number;taskCount?:number
  rows:{aim:number;label?:string;condition:string;status:string;rewards:{bid:number;name:string;num:number}[]}[];observations:TaskObservation[]
}
export interface TaskObservation {label:string;state:'info'|'pending'|'ready'|'failed';detail:string}
export interface TaskOutcome {task:string;kind:'completed'|'ready'|'queried'|'skipped'|'failed'|'pending'|'deferred';done:number;detail:string;remainingRewards?:number;observations?:TaskObservation[];writeResultUnknown?:boolean}
export interface InventorySnapshot {role:RoleSummary;generation:number;observedAt:string;requestedPages:number;minQuantity:number;epoch:number;pages:{page:number;label:string;capacity:number;openTimes:number;instances:number;packets:number}[];items:{page:number;baseId:number;name:string;quantity:number;instances:number}[]}
export interface TaskBatch { role:RoleSummary;generation:number;resources:ResourceSnapshot|null;results:TaskOutcome[];remaining:string[];stopReason:string|null;historyError:string|null;historyId:string|null;inventory:InventorySnapshot|null }
export interface ExecutionRecord { id:string;at:string;role:RoleSummary;generation:number;results:TaskOutcome[];verification?:{task:string;writeResultUnknown:boolean;mirrorFinalizationPending:boolean}[];remaining:string[];stopReason:string|null;resourcesQueried:number;steps?:ManualDailyHistoryStep[];stepSource?:'selectedTasks';caretakerMaintenance?:boolean }
export interface ExecutionHistoryPage {rows:ExecutionRecord[];total:number}
export type AccountBatchMode = 'loginOnly'|'tasks'
export type AccountBatchStatus = 'queued'|'connecting'|'running'|'connected'|'completed'|'incomplete'|'pending'|'failed'|'cancelled'|'disconnected'
export interface AccountBatchRow {
  id:string;account:string;channel:Channel;role:AccountBinding;status:AccountBatchStatus;phase:string;connected:boolean
  detail:string;results:TaskOutcome[];remaining:string[];historyId:string|null;historyError:string|null;resourcesQueried:number
  steps?:ManualDailyHistoryStep[]
}
export interface AccountBatchSnapshot {
  runId:string|null;mode:AccountBatchMode|'manualDaily'|'maintenance'|'readRecovery'|null;active:boolean;stopping:boolean;holdsSessions:boolean;concurrency:number;keys:string[];rows:AccountBatchRow[]
  cleanupError?:string|null;caretakerError?:string|null
}
