# Web search and web pages

On its own the agent reaches only the provider of your model. Two modules let it look
things up.

## Turn on web search

1. Open the **Marketplace** and choose **Web search**.
2. Choose who runs the search:

   | Service | What you need |
   | --- | --- |
   | SearXNG | The address of a server, your own or one you trust. Free |
   | Tavily | A key from Tavily. It has a free allowance |
   | Brave Search | A key from Brave |

3. Enter the address or the key and press **Turn on**.

![Choosing who runs the search](images/web-search.webp)

The service receives the words the agent searches for, and nothing else of the chat.

## Let it read pages

Turn on **Web pages** too. The agent then opens an address and reads the page as text. No
script runs and no cookie is kept. Each new website asks first, and **Always allow** covers
that website in this project.

Try it with "What changed in the last release of the libraries this project uses?"

## Read a page yourself

The **Page reader** module adds a **Reader** tab to the side panel. Links in a chat open
there as text, and a part you select can go into your next message. The agent cannot use
it.

## Addresses on your own network

Pages on this computer and in your home network are refused, so a web page cannot send the
agent there. To let it read your own development server, turn on **Settings > Agent >
Reach local addresses**.
