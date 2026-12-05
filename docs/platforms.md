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

- Upwork was the first draft-and-link choice. It is out of the MVP at the owner's request
  (2026-12-05) and comes back later. For the record, Upwork's Acceptable Use Policy §3.5 says
  "use a robot, spider, scraper, or similar mechanisms on our site without written permission"
  is not allowed (Wayback copy of `upwork.com/legal`, 2026-12-03). That makes it
  `draft_and_link` when it comes back.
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
