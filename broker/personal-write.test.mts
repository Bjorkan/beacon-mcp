import test from 'node:test';
import assert from 'node:assert/strict';
import { atlasPrecondition, writeRequest } from './personal-write.mts';
const key = 'a'.repeat(64);
const pin = {kind:'node',publicKey:key,name:'node',telemetryTiles:['humidity','pressure','gas','power']};
const atlas = {confirm:true,baseRevision:1,range:'7d',pins:[pin]};
test('Atlas requires revision, complete pin set and explicit confirmation', () => {
  assert.deepEqual(writeRequest('atlas_replace',atlas),{method:'PUT',path:'/me/atlas',body:{baseRevision:1,range:'7d',pins:[pin]}});
  for (const bad of [{...atlas,confirm:false},{...atlas,baseRevision:-1},{...atlas,range:'72h'},
    {...atlas,pins:[pin,pin]}, {...atlas,pins:[{...pin,tiles:['battery','battery','noise','rssi']}]},
    {...atlas,pins:[{...pin,userId:'other'}]}]) assert.equal(writeRequest('atlas_replace',bad),undefined);
});
test('alert thresholds use exact native units and target shape', () => {
  const rule = {confirm:true,target:{kind:'node',publicKey:key},kind:'telemetry_stopped',threshold:6,enabled:true};
  assert.equal(writeRequest('alert_upsert',rule).path,'/me/alerts/rules');
  for (const bad of [{...rule,threshold:360},{...rule,thresholdHigh:12},{...rule,enabled:undefined},
    {...rule,target:{...rule.target,userId:'other'}},{...rule,kind:'request_attention'}]) assert.equal(writeRequest('alert_upsert',bad),undefined);
  assert.equal(writeRequest('alert_delete',{confirm:true,id:'../devices'}),undefined);
  assert.equal(writeRequest('alert_channels',{confirm:true}),undefined);
  assert.deepEqual(writeRequest('alert_channels',{confirm:true,push:false}).body,{push:false});
});

test('Atlas removal precondition requires exact explicitly acknowledged identities', () => {
  const observer = {kind:'observer',observerPublicKey:'b'.repeat(64),name:'observer'};
  const current = {revision:1,pins:[pin,observer]};
  const next = {...atlas,pins:[pin]};
  const id = 'observer:' + observer.observerPublicKey;
  assert.equal(atlasPrecondition(current,next),'atlas_removals_mismatch');
  assert.equal(atlasPrecondition(current,{...next,removePins:[id]}),undefined);
  assert.equal(atlasPrecondition(current,{...next,removePins:['node:'+key]}),'atlas_removals_mismatch');
  assert.equal(atlasPrecondition(current,{...next,baseRevision:0,removePins:[id]}),'atlas_conflict');
  assert.equal(atlasPrecondition({...current,pins:[{}]},next),'invalid_atlas');
  assert.equal(writeRequest('atlas_replace',{...next,removePins:[id,id]}),undefined);
  assert.equal(writeRequest('atlas_replace',{...next,removePins:[id]}).body.removePins,undefined);
});
