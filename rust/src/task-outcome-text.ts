import type { TaskObservation, TaskOutcome } from './types'

const labels = {completed:'已完成',ready:'已就绪',queried:'已查询',skipped:'未执行',failed:'失败',pending:'待领取',deferred:'暂缓执行'}
const observationLabels = {info:'状态',pending:'待做',ready:'可领取',failed:'异常'}
// For these producers, pending represents an unresolved original attempt.
const nativeResults = new Set([
  'holy_refine',
  'donate','tower','equipmake','date','fastcombat','dispatch','battlepass',
  'stonedun','arena','usegift','guildboss','guildbox','element','heaven','bossrealm',
  'guildsecret','labyrinth','labyrinth_merchant','endless2','endless','heavenruins','sweep','blackshop',
  'interstellar','crossarena','crossladder','elitematch','arenateam','arenamany',
  'trial','training','practise','primus','recruit','stargodup','wish',
  'exchange','mallbuy','mallbuy_daily','homeworld','halidom','yanfu',
  'chains','valentine','totem','guildrace','guildwar','pvp','actchain','actclaim','starup','festivalclaim',
  'act_weekly','act_biweekly','act_daily','act_perm','act_other',
  'reset_daily','reset_2day','reset_3day','reset_weekly','reset_biweekly','reset_season',
])

function isUnverified(outcome: TaskOutcome, manualDaily?: boolean) {
  if (outcome.writeResultUnknown === true) return true
  return outcome.kind === 'pending' && (manualDaily || nativeResults.has(outcome.task))
}

export function outcomeLabel(outcome: TaskOutcome, manualDaily?: boolean) {
  return isUnverified(outcome, manualDaily) ? '待核实' : labels[outcome.kind]
}

export function remainingRewardLabel(outcome: TaskOutcome, manualDaily?: boolean) {
  return isUnverified(outcome, manualDaily) || outcome.task === 'giftcode' || nativeResults.has(outcome.task) ? '未完成' : '待领取'
}

export function observationLabel(observation: TaskObservation, outcome: TaskOutcome, manualDaily?: boolean) {
  return observation.state === 'pending' && isUnverified(outcome, manualDaily) ? '待核实' : observationLabels[observation.state]
}
