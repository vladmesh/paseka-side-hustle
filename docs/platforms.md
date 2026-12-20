# Platforms and their rules

The mode of a platform is the strongest of three that its terms allow:

- `auto_send`: the assistant may send the reply itself (after the owner's tap while
  `send_policy = confirm_each`, the default);
- `draft_and_link`: the assistant writes the draft; the owner applies by hand through the link;
- `notify_only`: the gig is only shown.

The program refuses a mode above a platform's `max_mode`. The assistant never bypasses a bot check,
never drives a browser as the main path, and sends at most `daily_send_cap` replies a day.

## MVP platforms

| Platform | Mode (max) | How gigs arrive | How a reply leaves | Terms (read 2026-12-05) |
|---|---|---|---|---|
| Himalayas | `auto_send` (`auto_send`) | Public jobs API `https://himalayas.app/jobs/api/search` (contractor and part-time), or the owner's Himalayas MCP `get_new_matches`; the alert mails `mail:Himalayas` of the job-pipeline digest | The assistant, as the owner's Personal Agent on his own Himalayas account (MCP server `https://mcp.himalayas.app/mcp`, OAuth once), calls `get_apply_link`. Screening questions go to «Ждёт вас» (answers never guessed). An email link means the reply goes by email from the owner's mailbox. An ATS form link means the gig falls back to `draft_and_link` with that link. Then `save_job` and `update_job_status = applied` in his Himalayas tracker. | [Terms](https://himalayas.app/terms) **30A**: "Clauses 30 and 93 do not restrict: use of our public API, job feeds and MCP server in line with their published documentation and rate limits; or an AI assistant or other software acting for one individual or organisation that has authorised it ("Personal Agent"). A Personal Agent must act only for that individual or organisation, using their own account or no account. It must give only truthful information, must not bypass any security feature, access control or use limit, and must not collect or republish data in bulk." **113(a)**: "Every Apply action for a job from Himalayas must use the applicationLink supplied by the API. Do not replace it with a direct employer or applicant tracking system link." MCP `get_apply_link`: "limited to 50 links per account per day". |
| Freelancer.com | `draft_and_link` (`draft_and_link`) | Only the platform's own alert mails to the owner's inbox (`mail:Freelancer` in the digest) | The owner opens the link and pastes the draft | [User Agreement](https://www.freelancer.com/about/terms) **33. Access and Interference**: "you will not use any robot, spider, scraper or other automated means to access the Website via any means, including for the avoidance of doubt access to our API or application programming interface, for any purpose without our express written permission." |

## Why these two

- Upwork is `draft_and_link`: its Acceptable Use Policy §3.5 says "use a robot, spider,
  scraper, or similar mechanisms on our site without written permission" is not allowed (Wayback
  copy of `upwork.com/legal`, 2026-12-03). Its jobs come only through Nibwright's alert mail (see
  "Upwork through Nibwright"), and the owner applies by hand with the draft.
- Himalayas was preferred to freelancermap for the auto-send slot:
  - Himalayas names an AI assistant acting for one person as allowed (30A), and has a public API
    and an MCP server with an apply-link tool.
  - freelancermap ([terms](https://www.freelancermap.com/term-and-conditions.html), state December
    2018) has no API or RSS for freelancers. Applications go only through its on-platform inbox,
    which would mean a browser. A Basic account gets 10 applications a month. §4(8) forbids
    "Open messages, multilevel marketing (MLM), sending spam messages as well as similar
    exploits".
- What auto-send on Himalayas really covers depends on how many contractor jobs give an email
  apply link rather than an ATS form. That share is unknown until the first week of use, and the
  feed shows it (`channel` of each sent gig).

## Not in the MVP

The other platforms of the owner's table of 53 come later, one row of `seed/platforms.json` and
one source mapping each. Freelancer.com's public API is not used as an input here because §33
forbids automated access to the API without written permission. The existing job-pipeline digest
reads it (`kind: freelancer_api` in `config/freelance.json`); that is the digest's question, not
this plugin's.

## 0.1.0: every platform of the owner (migration 0002)

The fetch reads the Himalayas feed `/jobs/api` itself (Terms 30A: the public API in line with its
documentation, by cursor, once an hour) and Freelancer.com's alert mails from the owner's inbox
(read only; §33 rules out the site and its API, not the owner's own mail), and Upwork's jobs from
Nibwright's alert mails (below). Every other platform is in the table for its card and its rule;
none is read automatically.

| key | mode (max) | why |
|---|---|---|
| himalayas | `draft_and_link` on the live store until the owner connects the Himalayas MCP, then `auto_send` (`auto_send`) | 30A, 113(a) above |
| freelancer_com | `draft_and_link` (`draft_and_link`) | §33 above |
| upwork | `draft_and_link` (`draft_and_link`) | AUP §3.5: no robot, spider, scraper without written permission; jobs arrive by Nibwright mail |
| peopleperhour | `draft_and_link` (`draft_and_link`) | acceptable use: no auto-responder, crawling or scraping |
| truelancer | `draft_and_link` (`draft_and_link`) | 10.A: no robots interfering with the Website |
| contra | `notify_only` (`notify_only`) | general prohibitions: no engine, tool or agent to access or search |
| mercor | `notify_only` (`notify_only`) | 2.2(b): no automated means beyond a human's browser; offers after the assessment |
| micro1 | `notify_only` (`notify_only`) | 5: no automated scripts, crawling or scraping |
| proxify | `notify_only` (`notify_only`) | no public terms; vetted placement, no job feed |
| lemon_io | `notify_only` (`notify_only`) | 20(K): no automated access "including use of AI agents, LLM-based tools" |
| yunojuno | `notify_only` (`notify_only`) | (e): no automated tool, robot or scraper |
| fiverr | `notify_only` (`notify_only`) | 8.8 (v), (viii): no bots or crawlers; buyers come to the gig |
| alignerr | `notify_only` (`notify_only`) | no auto-responder, no processes while logged out, no crawling |
| kaggle | `notify_only` (`notify_only`) | 4.3: no crawling or scraping; not a gig platform |
| outlier | `notify_only` (`notify_only`) | community guidelines: tasks by yourself, without bots or scripts |
| mentorcruise | `notify_only` (`notify_only`) | terms not readable (Cloudflare); no job feed |

`draft_and_link` means the assistant writes the draft and the owner applies by hand: nothing
touches the site. Sending is `confirm_each`: every send the assistant may make is asked first.

## Upwork through Nibwright

Nibwright (nibwright.com) is a third party that reads Upwork through Upwork's official API and
emails job alerts. It is connected to the owner's Upwork account with one saved search in
«Alert only» mode (no drafts, no credits spent) and email as its only channel; its terms allow
read-only use. The plugin reads those mails in the owner's Gmail (`mail_from` of `upwork` is
`nibwright.com`). The mails carry no Upwork link, so for each new gig the plugin opens the owner's
own Nibwright match page with the owner's Nibwright session (one GET of the dashboard, no
redirect followed) and takes the job's upwork.com link from it. It never opens Upwork or any
Upwork page (AUP 3.5), and Nibwright's terms (/legal/terms section 5) forbid only fake proposals,
breaking Upwork's terms, and reverse-engineering or reselling the service. A gig's link is its
upwork.com job, or its Nibwright match page when no session is stored or the page gives no job
link; the owner applies on Upwork by hand with the draft, as `draft_and_link` says.
