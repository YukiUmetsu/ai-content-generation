import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ProviderConnections } from "./provider-connections";
import { deleteProviderKey, loadProviderConnections, saveProviderKey } from "@/lib/api/provider-credentials";

vi.mock("@/lib/api/provider-credentials", () => ({
  loadProviderConnections: vi.fn(),
  saveProviderKey: vi.fn(),
  deleteProviderKey: vi.fn(),
}));

const missing = { id: "youtube" as const, configured: false, source: "missing" as const };
const keychain = { id: "youtube" as const, configured: true, source: "keychain" as const };
const fish = {id:"fish" as const,configured:false,source:"missing" as const};
const telegram = {id:"telegram" as const,configured:false,source:"missing" as const};

beforeEach(() => {
  // Resetting every mock also clears the test environment's matchMedia shim,
  // which makes motion-enabled Buttons fail during React's next render.
  vi.clearAllMocks();
  vi.mocked(loadProviderConnections).mockResolvedValue([missing,fish,telegram]);
  vi.mocked(saveProviderKey).mockResolvedValue(keychain);
  vi.mocked(deleteProviderKey).mockResolvedValue(undefined);
});

describe("ProviderConnections", () => {
  it("shows local Keychain state, a password-only key field, and no readback", async () => {
    vi.mocked(loadProviderConnections).mockResolvedValue([keychain,fish,telegram]);
    render(<ProviderConnections locale="en" />);
    expect(await screen.findByText(/Saved in macOS Keychain/i)).toBeInTheDocument();
    const field = screen.getByLabelText(/YouTube Data API key/i);
    expect(field).toHaveAttribute("type", "password");
    expect(field).toHaveValue("");
    expect(screen.getAllByText(/never displayed again/i)).toHaveLength(3);
    expect(screen.getByRole("button", { name: /Remove saved key/i })).toBeInTheDocument();
  });

  it("saves through the secure API, clears the field, and refreshes status", async () => {
    vi.mocked(loadProviderConnections).mockResolvedValueOnce([missing,fish,telegram]).mockResolvedValueOnce([keychain,fish,telegram]);
    const user = userEvent.setup();
    render(<ProviderConnections locale="en" />);
    await screen.findAllByText(/Not configured/i);
    const field = screen.getByLabelText(/YouTube Data API key/i);
    await user.type(field, "youtube-private-key");
    await user.click(screen.getAllByRole("button", { name: /Save to Keychain/i })[0]);
    await waitFor(() => expect(saveProviderKey).toHaveBeenCalledWith("youtube","youtube-private-key","en"));
    await waitFor(() => expect(field).toHaveValue(""));
    expect(await screen.findByText(/Saved in macOS Keychain/i)).toBeInTheDocument();
    expect(screen.queryByText("youtube-private-key")).not.toBeInTheDocument();
  });

  it("requires confirmation to delete and reflects fallback environment status", async () => {
    vi.mocked(loadProviderConnections).mockResolvedValueOnce([keychain,fish,telegram]).mockResolvedValueOnce([
      { id: "youtube", configured: true, source: "environment" },fish,telegram,
    ]);
    const confirm = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValueOnce(true);
    const user = userEvent.setup();
    render(<ProviderConnections locale="en" />);
    await screen.findByText(/Saved in macOS Keychain/i);
    await user.click(screen.getByRole("button", { name: /Remove saved key/i }));
    expect(deleteProviderKey).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: /Remove saved key/i }));
    await waitFor(() => expect(deleteProviderKey).toHaveBeenCalledWith("youtube"));
    await waitFor(() => expect(screen.getAllByRole("status")[0]).toHaveTextContent("Environment variable in use"));
    expect(confirm).toHaveBeenCalledTimes(2);
    confirm.mockRestore();
  });

  it("shows unavailable storage and Japanese help without leaking errors", async () => {
    vi.mocked(loadProviderConnections).mockResolvedValue([
      { id: "youtube", configured: false, source: "unavailable" },fish,telegram,
    ]);
    render(<ProviderConnections locale="ja" />);
    expect(await screen.findByText(/キーチェーンを利用できません/)).toBeInTheDocument();
    expect(screen.getByLabelText(/YouTube Data API キー/)).toHaveAttribute("type", "password");
    expect(screen.getAllByRole("button", { name: /キーチェーンに保存/ })[0]).toBeDisabled();
  });

  it("saves Fish Audio independently without retaining the secret or exposing Pexels API keys", async () => {
    const user=userEvent.setup();
    vi.mocked(loadProviderConnections).mockResolvedValueOnce([missing,fish,telegram])
      .mockResolvedValue([missing,{...fish,configured:true,source:"keychain"},telegram]);
    render(<ProviderConnections locale="en" />);
    await screen.findAllByText("Not configured");
    const fishInput=screen.getByLabelText(/Fish Audio API key/i);
    await user.type(fishInput,"fish-private-secret");
    await user.click(screen.getAllByRole("button",{name:"Save to Keychain"})[1]);
    await waitFor(()=>expect(saveProviderKey).toHaveBeenCalledWith("fish","fish-private-secret","en"));
    expect(fishInput).toHaveValue("");
    expect(screen.queryByLabelText(/Pexels API key/i)).not.toBeInTheDocument();
    expect(document.body.textContent).not.toContain("private-secret");
  });

  it("lists the Telegram bot for the daily news top 3 and saves its token", async () => {
    const user=userEvent.setup();
    vi.mocked(loadProviderConnections).mockResolvedValueOnce([missing,fish,telegram])
      .mockResolvedValue([missing,fish,{...telegram,configured:true,source:"environment"}]);
    render(<ProviderConnections locale="en" />);
    await screen.findAllByText("Not configured");
    expect(screen.getByText("Telegram bot")).toBeInTheDocument();
    expect(screen.getByText("Daily news top 3 and pick buttons")).toBeInTheDocument();
    expect(screen.queryByLabelText(/Telegram bot API key/i)).not.toBeInTheDocument();
    const field=screen.getByLabelText(/Telegram bot token/i);
    expect(field).toHaveAttribute("type","password");
    expect(field).toHaveAttribute("placeholder","Paste a bot token");
    expect(screen.getByLabelText(/YouTube Data API key/i)).toHaveAttribute("placeholder","Paste an API key");
    await user.type(field,"123456:telegram-private-token");
    await user.click(screen.getAllByRole("button",{name:"Save to Keychain"})[2]);
    await waitFor(()=>expect(saveProviderKey).toHaveBeenCalledWith("telegram","123456:telegram-private-token","en"));
    expect(field).toHaveValue("");
    expect(await screen.findByText(/Using CONTENTGEN_TELEGRAM_BOT_TOKEN/)).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("private-token");
  });

  it("asks for the save in the page's language and shows its Japanese error", async () => {
    const user=userEvent.setup();
    vi.mocked(loadProviderConnections).mockResolvedValue([missing,fish,telegram]);
    vi.mocked(saveProviderKey).mockRejectedValueOnce(Error("Telegram ボットトークンは BotFather が発行した形のまま入力してください。"));
    render(<ProviderConnections locale="ja" />);
    const field=await screen.findByLabelText(/Telegram ボットトークン/);
    await user.type(field,"123456:bad");
    await user.click(screen.getAllByRole("button",{name:"キーチェーンに保存"})[2]);
    await waitFor(()=>expect(saveProviderKey).toHaveBeenCalledWith("telegram","123456:bad","ja"));
    expect(await screen.findByText("Telegram ボットトークンは BotFather が発行した形のまま入力してください。")).toBeInTheDocument();
  });

  it("names the Telegram secret a bot token in Japanese and when removing it", async () => {
    const user=userEvent.setup();
    const saved={...telegram,configured:true,source:"keychain" as const};
    vi.mocked(loadProviderConnections).mockResolvedValue([keychain,fish,saved]);
    const confirm=vi.spyOn(window,"confirm").mockReturnValue(false);
    const {unmount}=render(<ProviderConnections locale="ja" />);
    const field=await screen.findByLabelText(/Telegram ボットトークン/);
    expect(field).toHaveAttribute("placeholder","ボットトークンを貼り付け");
    expect(screen.getByLabelText(/YouTube Data API キー/)).toHaveAttribute("placeholder","キーを貼り付け");
    await user.click(screen.getByRole("button",{name:"保存したボットトークンを削除"}));
    expect(confirm).toHaveBeenLastCalledWith("保存されたボットトークンをキーチェーンから削除しますか？");
    await user.click(screen.getByRole("button",{name:"保存キーを削除"}));
    expect(confirm).toHaveBeenLastCalledWith("保存された API キーをキーチェーンから削除しますか？");
    unmount();
    render(<ProviderConnections locale="en" />);
    await user.click(await screen.findByRole("button",{name:"Remove saved bot token"}));
    expect(confirm).toHaveBeenLastCalledWith("Remove the saved Telegram bot token from macOS Keychain?");
    await user.click(screen.getByRole("button",{name:"Remove saved key"}));
    expect(confirm).toHaveBeenLastCalledWith("Remove the saved YouTube Data API v3 API key from macOS Keychain?");
    expect(deleteProviderKey).not.toHaveBeenCalled();
    confirm.mockRestore();
  });

  it("says bot token on the whole Telegram card, from the helper line to the messages", async () => {
    const user=userEvent.setup();
    const saved={...telegram,configured:true,source:"keychain" as const};
    vi.mocked(loadProviderConnections).mockResolvedValue([missing,fish,saved]);
    const confirm=vi.spyOn(window,"confirm").mockReturnValue(true);
    render(<ProviderConnections locale="en" />);
    expect(await screen.findByText("Enter a new bot token to save or replace it. The saved token is never displayed again.")).toBeInTheDocument();
    expect(screen.getAllByText("Enter a new key to save or replace it. The saved key is never displayed again.")).toHaveLength(2);
    await user.type(screen.getByLabelText(/Telegram bot token/i),"123456:telegram-private-token");
    await user.click(screen.getAllByRole("button",{name:"Save to Keychain"})[2]);
    expect(await screen.findByRole("alert")).toHaveTextContent("Telegram bot token saved securely.");
    await user.click(screen.getByRole("button",{name:"Remove saved bot token"}));
    await waitFor(()=>expect(deleteProviderKey).toHaveBeenCalledWith("telegram"));
    expect(await screen.findByText("Saved bot token removed from Keychain.")).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/Telegram bot (API )?key/);
    confirm.mockRestore();
  });

  it("names and describes every provider in Japanese", async () => {
    const user=userEvent.setup();
    const saved={...telegram,configured:true,source:"keychain" as const};
    vi.mocked(loadProviderConnections).mockResolvedValue([missing,fish,saved]);
    const confirm=vi.spyOn(window,"confirm").mockReturnValue(true);
    render(<ProviderConnections locale="ja" />);
    expect(await screen.findByText("Telegram ボット")).toBeInTheDocument();
    expect(screen.getByText("毎日のニュース上位3本と選択ボタン")).toBeInTheDocument();
    expect(screen.getByText("YouTube Data API v3")).toBeInTheDocument();
    expect(screen.getByText("リサーチと定期的なトピック収集")).toBeInTheDocument();
    expect(screen.getByText("Fish Audio")).toBeInTheDocument();
    expect(screen.getByText("ナレーションとシーン音声のプレビュー（音声の使用許可が必要）")).toBeInTheDocument();
    for (const english of ["Telegram bot","Daily news top 3 and pick buttons","Research and scheduled topic collection"]) {
      expect(screen.queryByText(english)).not.toBeInTheDocument();
    }
    expect(screen.getByText("新しいボットトークンを入力すると置き換えられます。保存後はトークンを再表示できません。")).toBeInTheDocument();
    expect(screen.getByRole("button",{name:"Telegram ボット の接続状態を更新"})).toBeInTheDocument();
    await user.type(screen.getByLabelText(/Telegram ボットトークン/),"123456:telegram-private-token");
    await user.click(screen.getAllByRole("button",{name:"キーチェーンに保存"})[2]);
    expect(await screen.findByText("ボットトークンを安全に保存しました。")).toBeInTheDocument();
    await user.click(screen.getByRole("button",{name:"保存したボットトークンを削除"}));
    expect(await screen.findByText("保存されたボットトークンを削除しました。")).toBeInTheDocument();
    confirm.mockRestore();
  });
});
