import assert from 'node:assert/strict';
import {agentCommands, agentCommandUpdate, matchingAgentCommands, agentCommandText, completeAgentCommand} from '../src/lib/agent-commands.ts';

const first = agentCommandUpdate({sessionUpdate: 'available_commands_update', availableCommands: [
  {name: 'review', description: 'Review code', input: {hint: 'files to review'}},
  {name: 'compact', description: 'Compact context'},
]});
assert.deepEqual(first[0], {name: 'review', description: 'Review code', input: {hint: 'files to review'}});
assert.deepEqual(matchingAgentCommands(first, '/RE').map(command => command.name), ['review']);
assert.deepEqual(matchingAgentCommands(first, '/review file.ts'), [], 'arguments close the command picker');
assert.deepEqual(matchingAgentCommands(first, 'ordinary text'), []);
assert.deepEqual(agentCommandUpdate({sessionUpdate: 'available_commands_update', availableCommands: []}), [], 'an empty publication clears previous commands');
assert.equal(agentCommandUpdate({sessionUpdate: 'agent_message_chunk', content: {text: '/review'}}), null, 'message text is not a command announcement');
assert.deepEqual(agentCommandUpdate({sessionUpdate: 'available_commands_update', availableCommands: [{name: 'session', description: 'Statistics'}]}).map(command => command.name), ['session'], 'a new publication replaces the complete list');
assert.deepEqual(agentCommands([{name: 'review'}, {name: 'review'}, {name: '/bad'}, {name: 'two words'}, null]), [{name: 'review', description: ''}]);
assert.deepEqual(agentCommands(null), []);
const advertised=agentCommands([{name:'review'},{name:'$build',description:'Build the project'},{name:'$deploy'}]);
assert.equal(agentCommandText('review'),'/review');
assert.equal(agentCommandText('$build'),'$build');
assert.deepEqual(matchingAgentCommands(advertised,'/').map(c=>c.name),['review'],'skills do not become slash commands');
assert.deepEqual(matchingAgentCommands(advertised,'$').map(c=>c.name),['$build','$deploy']);
assert.deepEqual(matchingAgentCommands(advertised,'先用 $BU').map(c=>c.name),['$build']);
assert.deepEqual(matchingAgentCommands(advertised,'use $unknown'),[],'only published names can complete');
assert.deepEqual(matchingAgentCommands(advertised,'price$build'),[],'a prefix inside a word is literal text');
assert.deepEqual(matchingAgentCommands(advertised,'use $build now',8,8).map(c=>c.name),['$build'],'caret can complete in the middle');
assert.deepEqual(matchingAgentCommands(advertised,'$build',0,6),[],'selected text is not a completion token');
assert.deepEqual(completeAgentCommand('先用 $bu 再检查','$build',6,6),{text:'先用 $build 再检查',cursor:10});
assert.deepEqual(completeAgentCommand('use $buZZ suffix','$build',7,7),{text:'use $build suffix',cursor:11},'replace the complete token and preserve suffix');
assert.deepEqual(completeAgentCommand('/re','review'),{text:'/review ',cursor:8});
assert.equal(completeAgentCommand('$build','review'),null,'completion cannot cross trigger types');
assert.deepEqual(matchingAgentCommands(advertised,'@browser'),[],'tool/app mentions need their own adapter contract');
console.log('Agent commands: publication, prefixes, exact invocation, caret replacement, selection, malformed data and message isolation passed');
