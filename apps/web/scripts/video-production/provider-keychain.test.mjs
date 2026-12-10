import assert from "node:assert/strict";
import {test} from "node:test";
import {productionProviderKey,storeProviderKey} from "./provider-keychain.mjs";

test("Fish fetches its macOS Keychain account without a browser API",async()=>{
  const calls=[];
  const read=async(path,args)=>{calls.push({path,args});return {stdout:"  mock-provider-secret  \n"};};
  assert.equal(await productionProviderKey("fish",{platform:"darwin",read,env:{}}),"mock-provider-secret");
  assert.deepEqual(calls.map(call=>call.args[4]),["fish-audio-api"]);
  assert.ok(calls.every(call=>call.path==="/usr/bin/security"));
});

test("the Telegram bot token uses the account the Rust server reads",async()=>{
  const calls=[];
  const read=async(path,args)=>{calls.push(args[4]);return {stdout:"123456:mock-bot-token\n"};};
  assert.equal(await productionProviderKey("telegram",{platform:"darwin",read,env:{}}),"123456:mock-bot-token");
  assert.deepEqual(calls,["telegram-bot-token"]);
  const env={CONTENTGEN_TELEGRAM_BOT_TOKEN:"123456:env-bot-token"};
  assert.equal(await productionProviderKey("telegram",{platform:"linux",env}),env.CONTENTGEN_TELEGRAM_BOT_TOKEN);
});

test("missing or denied Keychain entries use explicit env fallback without exposing OS diagnostics",async()=>{
  const env={FISH_AUDIO_API_KEY:"fallback-fish-secret"};
  assert.equal(await productionProviderKey("fish",{platform:"darwin",env,
    read:async()=>{throw Error("private OS credential detail");}}),env.FISH_AUDIO_API_KEY);
  assert.equal(await productionProviderKey("fish",{platform:"linux",env}),env.FISH_AUDIO_API_KEY);
  await assert.rejects(productionProviderKey("pexels"),/Unknown production credential provider/);
});

test("a secret goes to security -i on stdin, and the save is read back",async()=>{
  const commands=[];
  let saved="";
  const run=async(input)=>{commands.push(input);saved=/-w "([^"]*)"/u.exec(input)[1];};
  const read=async(path,args)=>({stdout:args[4]==="tiktok-refresh-token"?`${saved}\n`:""});
  await storeProviderKey("tiktok-refresh-token","rft.new-token!1234",{platform:"darwin",run,read});
  assert.deepEqual(commands,['add-generic-password -U -s "com.contentgen.local.credentials" -a "tiktok-refresh-token" -w "rft.new-token!1234"\n']);
  await assert.rejects(storeProviderKey("youtube-refresh-token","1//refresh-token",{platform:"darwin",run,read}),/did not save/);
  await assert.rejects(storeProviderKey("tiktok-refresh-token","rft.ok-token",{platform:"darwin",run:async()=>{throw Error("private OS detail");},read}),/^Error: The Keychain did not save the secret\.$/);
  for(const value of ['has"quote-x','back\\slash-x',"line\nbreak-x","short","ユニコード-token"])
    await assert.rejects(storeProviderKey("tiktok-refresh-token",value,{platform:"darwin",run,read}),/cannot take/);
  await assert.rejects(storeProviderKey("tiktok-refresh-token","rft.ok-token",{platform:"linux",run,read}),/not available on this system/);
  await assert.rejects(storeProviderKey("pexels","rft.ok-token",{platform:"darwin",run,read}),/Unknown production credential provider/);
  assert.equal(commands.length,2);   // refused values never reach security
});
