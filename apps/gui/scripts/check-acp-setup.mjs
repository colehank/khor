import assert from 'node:assert/strict';
import {readdirSync} from 'node:fs';
import {agentBrand,agentPresentation,conversationAgents,conversationLaunchAgents,conversationRecents,agentSetupFailure,configValueName} from '../src/lib/acp-session.ts';

assert.equal(agentPresentation('codex').name,'Codex');
assert.equal(agentPresentation('claude').native,true);
assert.equal(agentPresentation('codex-acp').name,'Codex');
assert.equal(agentPresentation('claude-acp').native,false);
assert.equal(agentPresentation('custom-acp').name,'custom');
assert.equal(agentPresentation('Claude Agent (ACP)').name,'Claude');
assert.equal(agentPresentation(' Codex (ACP) ').name,'Codex');
assert.equal(agentPresentation('reviewer_acp').name,'reviewer');
assert.equal(agentPresentation('acp-research').name,'acp-research','Only the protocol suffix is removed');
assert.equal(agentPresentation('my-acp-agent').name,'my-acp-agent');
for(const name of ['dsh','deepseek-harness','deepseek-harness-acp'])assert.equal(agentPresentation(name).name,'DeepSeek Harness');
const registered=['codex-acp','claude-acp','reviewer-acp','reviewer'];
assert.deepEqual(conversationAgents(registered),['claude','codex','dsh','reviewer-acp'],'One visible choice per agent');
const restored=conversationAgents(registered,'codex-acp');
assert.deepEqual(restored,['claude','codex-acp','dsh','reviewer-acp'],'Remembered connections retain their exact routing identifier');
assert.deepEqual(conversationAgents(['deepseek-harness-acp','dsh']),['claude','codex','dsh']);
assert.deepEqual(conversationAgents(['deepseek-harness-acp'],'deepseek-harness-acp'),['claude','codex','deepseek-harness-acp']);
const configured=[{name:'codex-acp',registered:false},{name:'reviewer-acp',registered:true},{name:'reviewer',registered:true},{name:'absent-default',registered:false}];
assert.deepEqual(conversationLaunchAgents(configured,[]),['reviewer-acp','reviewer'],'explicit ACP routes do not require a known installer or a vendor name');
assert.deepEqual(conversationLaunchAgents(configured,[{id:'claude',registry:'claude-acp'}]),['claude','reviewer-acp','reviewer'],'automatic defaults still require a detected ACP road');
assert.deepEqual(conversationLaunchAgents([{name:'codex-acp',registered:true}],[],'codex-acp'),['codex-acp'],'an explicit override of a shipped name survives missing automatic installation');
assert.deepEqual(conversationRecents(['agent:reviewer','agent:reviewer-acp'],['reviewer-acp','reviewer']),['agent:reviewer','agent:reviewer-acp'],'same display label never reroutes a configured identity');
assert.deepEqual(conversationRecents(['agent:codex','term:claude','agent:codex-acp','agent:reviewer'],restored),['agent:codex-acp','term:claude','agent:reviewer-acp'],'Grouped choices keep recent order without changing saved connections');
for(const reason of ['npm_cache_unavailable','npm_package_unavailable','npm_download_failed','node_unavailable']){
  const message=agentSetupFailure(reason,'transport closed token=private');
  assert.ok(message&&!message.includes('private'));
}
assert.equal(agentSetupFailure(null,'Error: Incoming transport closed: {"method":"initialize"}'),'未能连接智能体，请重试');
assert.equal(agentSetupFailure(null,'Permission denied'),'Permission denied');
assert.equal(agentSetupFailure(null,null),'无法读取智能体能力');
const opaque='["deepseek-official","deepseek-flash"]';
const model={id:'model',name:'Model',type:'select',currentValue:opaque,options:[{group:'deepseek-official',name:'DeepSeek',options:[{value:opaque,name:'DeepSeek-V4.1-Flash'}]}]};
assert.equal(configValueName(model),'DeepSeek-V4.1-Flash');
assert.equal(model.currentValue,opaque,'Presentation must not rewrite the routing value');
assert.equal(configValueName({...model,currentValue:'unlisted'}),'unlisted');

// A brand is shared across CLI and ACP identities. The original route stays intact.
for (const [label, aliases] of [
  ['Pi', ['pi', 'pi-acp', 'pi_agent']],
  ['Antigravity', ['agy', 'antigravity', 'antigravity-acp']],
  ['Gemini CLI', ['gemini', 'gemini-cli', 'gemini-acp']],
  ['Kimi Code', ['kimi', 'kimi-code', 'kimi-cli']],
  ['GitHub Copilot', ['copilot_cli', 'github-copilot-cli']],
]) {
  for (const id of aliases) assert.equal(agentPresentation(id).name, label);
}
assert.equal(agentPresentation('my-pi-helper').name, 'my-pi-helper');
assert.deepEqual(conversationLaunchAgents([{name:'pi-acp',registered:true}], [{id:'pi'}]), ['pi','pi-acp']);

console.log('Agent setup: protocol-free names, single choices, preserved routing and recents, finite startup causes and private stderr isolation passed');

const variants = ['opencode','opencode2','qoder','qoder-cn','claude-agent-teams'];
assert.deepEqual(conversationAgents(variants).slice(3),variants);
assert.deepEqual(conversationRecents(['agent:qoder-cn'],['qoder']),['agent:qoder-cn']);
for(const file of readdirSync(new URL('../src/assets/brands/agents/',import.meta.url))){
  const id = file.replace(/\.svg$/,'');
  assert.equal(agentBrand(id)?.id,id);
}
