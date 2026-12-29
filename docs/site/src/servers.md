# GitHub and other services

MCP servers give the agent the tools of other programs and services. This page connects
GitHub. The others work the same way.

## Connect GitHub

1. On GitHub, make a fine-grained personal access token. Give it only the repositories and
   rights the agent should have, for example reading code and writing issues.
2. In Argentum, open the **Marketplace** and choose **GitHub**.
3. Press **Turn on** and paste the token. It goes to the credential store of your system
   and is sent only to GitHub.

![The page of the GitHub server](images/server-github.webp)

Now ask, for example, "Which open issues are about the importer?". Each tool of the server
asks before its first use. **Always allow** covers that one tool in this project.

## Servers that come to you

| Server | What it does | Needs |
| --- | --- | --- |
| GitHub | Issues, pull requests, reviews, workflow runs | A token |
| Playwright | Opens, clicks and tests web pages in a real browser | Node.js |
| Context7 | Current documentation of libraries | Nothing |
| DeepWiki | Answers questions about public repositories | Nothing |
| Microsoft Learn | Documentation of Windows, .NET and Azure | Nothing |
| Hugging Face | Finds models, data and papers | Nothing |
| Cloudflare docs | Documentation of Cloudflare | Nothing |

## Any other server

**Marketplace > Add your own** takes an address or a command. A server that you already
use in Claude Code, Codex or OpenCode can be [brought in](bring-in.md).

A server that runs as a program on this computer has the rights of your account. Argentum
remembers the exact program you agreed to and asks again when it changes. Programs work on
Windows for now, and servers that need a sign-in page are not supported yet.
