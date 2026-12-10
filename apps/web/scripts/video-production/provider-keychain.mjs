/** Resolve local production credentials only inside the Node worker.
 *  The Rust Settings API is intentionally write-only; do not add secret
 *  readback routes, persist keys to a project, or send them to the browser.
 */
import { execFile, spawn } from "node:child_process";
import { promisify } from "node:util";

const exec = promisify(execFile);
const providers = Object.freeze({
  fish: { account: "fish-audio-api", environment: "FISH_AUDIO_API_KEY" },
  telegram: { account: "telegram-bot-token", environment: "CONTENTGEN_TELEGRAM_BOT_TOKEN" },
  // Only the publish CLI uses these accounts. The Rust server does not read them.
  "youtube-client-id": { account: "youtube-upload-client-id", environment: "CONTENTGEN_YOUTUBE_OAUTH_CLIENT_ID" },
  "youtube-client-secret": { account: "youtube-upload-client-secret", environment: "CONTENTGEN_YOUTUBE_OAUTH_CLIENT_SECRET" },
  "youtube-refresh-token": { account: "youtube-upload-refresh-token", environment: "CONTENTGEN_YOUTUBE_REFRESH_TOKEN" },
  "tiktok-client-key": { account: "tiktok-client-key", environment: "CONTENTGEN_TIKTOK_CLIENT_KEY" },
  "tiktok-client-secret": { account: "tiktok-client-secret", environment: "CONTENTGEN_TIKTOK_CLIENT_SECRET" },
  "tiktok-refresh-token": { account: "tiktok-refresh-token", environment: "CONTENTGEN_TIKTOK_REFRESH_TOKEN" },
});

/** The macOS Keychain account names must match crates/server/src/credentials.rs. */
export async function productionProviderKey(provider,{env=process.env,platform=process.platform,read=exec}={}){
  const entry=providers[provider];
  if(!entry)throw Error("Unknown production credential provider.");
  if(platform==="darwin"){
    try{
      const result=await read("/usr/bin/security",["find-generic-password", "-s",
        "com.contentgen.local.credentials", "-a",entry.account,"-w"],
      {timeout:5000,maxBuffer:2048,windowsHide:true});
      const key=String(result.stdout??"").trim();
      if(key.length>=8&&key.length<=512&&!/[\r\n\0]/u.test(key))return key;
    }catch{
      // A missing/locked Keychain entry must not leak OS error output.
      // An explicitly configured environment variable remains usable.
    }
  }
  const fallback=env[entry.environment];
  return typeof fallback==="string"&&fallback.trim()===fallback&&fallback.length>=8&&
    fallback.length<=512&&!/[\r\n\0]/u.test(fallback)?fallback:"";
}

/** Send one command to `security -i` on stdin, so the secret is not in the process arguments. */
function runSecurity(input) {
  return new Promise((resolveRun, reject) => {
    const child = spawn("/usr/bin/security", ["-i"], { stdio: ["pipe", "ignore", "ignore"], windowsHide: true });
    const timer = setTimeout(() => child.kill(), 5000);
    child.on("error", (error) => { clearTimeout(timer); reject(error); });
    child.on("close", (code) => { clearTimeout(timer); resolveRun(code); });
    child.stdin.end(input);
  });
}

/** Save a secret in the macOS Keychain, then read it back to prove the save. */
export async function storeProviderKey(provider, value, { platform = process.platform, run = runSecurity, read = exec } = {}) {
  const entry = providers[provider];
  if (!entry) throw Error("Unknown production credential provider.");
  if (platform !== "darwin") throw Error("The macOS Keychain is not available on this system, so the secret cannot be saved.");
  // The value goes between double quotes in a `security -i` command line.
  if (typeof value !== "string" || value.length < 8 || value.length > 512 || !/^[\x20-\x7e]+$/u.test(value) || /["\\]/u.test(value)) {
    throw Error("The secret has characters that the Keychain command cannot take.");
  }
  try {
    await run(`add-generic-password -U -s "com.contentgen.local.credentials" -a "${entry.account}" -w "${value}"\n`);
  } catch {
    throw Error("The Keychain did not save the secret.");
  }
  if (await productionProviderKey(provider, { env: {}, platform, read }) !== value) throw Error("The Keychain did not save the secret.");
}
