# Give your agent the docs

You give your agent Taji's docs as Markdown, as an index, one page or the whole set, so it answers from the page and not from memory. You need the URL of a page or of the index; Taji does not have to be running.

The docs are at `https://docs.taji.is`. Every URL below is on it.

## 1. Point your agent at the index

`https://docs.taji.is/llms.txt` is the index: Taji in one paragraph, then every page as a link to its Markdown with one sentence on what it holds, grouped as the site's tabs are. The Contribute pages sit under `## Optional`, which an agent may skip. An agent that reads it first picks the pages a task needs and opens only those.

Paste this before a task:

> Before you start, read https://docs.taji.is/llms.txt. It indexes Taji's docs, and each link is a Markdown page. Open the pages my task needs, then add an RSI to my SPY chart.

## 2. Hand over one page

Add `.md` to a page's URL: `https://docs.taji.is/guide/agent` becomes `https://docs.taji.is/guide/agent.md`. The Markdown is the page as written. A link to another page points at that page's `.md`, a link to code points at GitHub, and the first line names the index.

Paste this to have an agent read one page:

> Read https://docs.taji.is/guide/agent.md so I can ask questions about it.

## 3. Hand over everything

`https://docs.taji.is/llms-full.txt` is every page in one file, each under a comment naming its URL. It is about 1.5 MB: use it for a tool that reads files, not for a chat.

## 4. Use the menus

Every page carries a page menu under its title:

- **Copy page** copies the page's Markdown.
- **View as Markdown** opens the page's `.md`.
- **Open in Claude** and **Open in Grok** open that assistant in a new tab with the prompt "Read the page's `.md` URL so I can ask questions about it." filled in. Claude's also copies the prompt, to paste if the box opens empty.
- **Open in ChatGPT** does the same, with search on so it can fetch the page.
- **Open in Gemini** opens Gemini and copies the prompt: you paste it.

The **For agents** menu in the header holds the index and the whole set, each with a link and **Copy URL**. On a page, it also has **This page as Markdown**, and it links the Taji skill and [Connect over MCP](../guide/agent.md).

> [!NOTE]
> An assistant on the web reads a URL from its servers: it reaches the docs, never your Taji. To let an agent act, [connect it over MCP](../guide/agent.md).

## Next

- [Build with AI](README.md): which door your agent needs.
- [Connect your agent](../guide/agent.md): register the bridge and install the skill.
- [The Taji skill](../../agent/skills/taji/SKILL.md): how your agent drives Taji once it is connected.
