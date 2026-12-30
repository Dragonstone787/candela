# Lights for coding agents

While Claude Code or Codex works, you can do something else and still see when it needs you. Your keyboard, or any other
device, is amber while the agent waits for you, blue while it works and green when it is done.

1. Turn on **Coding agents** in **Modules** and open it.
2. Choose your agent under **Set-up** and click **Copy**.
3. Paste the lines into the file the page names. If the file already has `hooks`, add them there.
4. In Codex, type `/hooks` once and allow them.

Candela only learns whether the agent waits, works or is done, and never sees your prompts or files. After you approve
something, the light stays amber until that step ends.

## If the agent runs somewhere else

If the agent runs in WSL, put the lines into the settings inside WSL and use `/mnt/c/Program Files/Candela/candela.exe`
as the program.

If the agent runs on another computer, for example over SSH, [pair](other-computers.md) that computer first. Save the
code there as `~/.candela-code`, readable by you alone. Then use this script in place of `candela agent`, with your PC's
address:

```sh
#!/bin/sh
# candela-agent waiting|working|done|off
curl -s -m 2 -o /dev/null -H "Authorization: Bearer $(cat ~/.candela-code)" \
  -H "Content-Type: application/json" -d "{\"name\":\"Server\",\"state\":\"$1\"}" \
  http://192.168.1.20:7733/api/agents || true
```
