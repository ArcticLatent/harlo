## 2026-11-24 23:29 · cold-cache · openai/gpt-6.2-sol

Revision 1c720bad with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10). First run of the cold-cache clearing.

| arm | changes work (textwrap, argparse, difflib) | steps | reads | cleared | prompt tokens | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | +++ |    25 |    16 |       0 |  1,215,257 |   1,643 |   1.817 |   2.039 |
|  on | +++ |    28 |    16 |       5 |  1,040,508 |   1,723 |   1.857 |   1.916 |
| off | +++ |    25 |    16 |       0 |  1,224,477 |   1,645 |   2.169 |   2.423 |
|  on | +++ |    25 |    15 |       5 |    909,874 |   1,608 |   1.656 |   1.716 |

Per prompt (steps / reads / prompt tokens / $ if cold):

- off: 13 / 11 / 423,696 / 0.827; 6 / 3 / 391,171 / 0.424; 3 / 1 / 199,405 / 0.351; 3 / 1 / 200,985 / 0.437
- on: 15 / 13 / 527,024 / 0.966; 6 / 1 / 232,305 / 0.415; 3 / 1 / 118,962 / 0.188; 4 / 1 / 162,217 / 0.346
- off: 15 / 13 / 522,524 / 1.006; 4 / 1 / 274,524 / 0.488; 3 / 1 / 212,685 / 0.462; 3 / 1 / 214,744 / 0.467
- on: 13 / 11 / 423,729 / 0.746; 5 / 2 / 196,843 / 0.417; 3 / 1 / 122,513 / 0.196; 4 / 1 / 166,789 / 0.356

## 2026-11-25 01:15 · cold-cache · openai/gpt-6.2-sol

Revision 1c720bad with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10). Second run: requests carry prompt_cache_key, cache writes counted apart.

| arm | changes work (textwrap, argparse, difflib) | steps | reads | cleared | prompt tokens | from cache | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | +++ |    27 |    18 |       0 |  1,287,843 |  30% |   1,681 |   1.858 |   2.076 |
|  on | +++ |    24 |    17 |       4 |    831,786 |  12% |   1,696 |   1.475 |   1.626 |
| off | +++ |    28 |    19 |       0 |  1,303,892 |  25% |   1,832 |   1.990 |   2.335 |
|  on | ++- |    25 |    16 |       7 |    824,663 |   5% |   1,518 |   1.575 |   1.682 |

Per prompt (steps / reads / prompt tokens / from cache / $ if cold):

- off: 16 / 14 / 563,689 / 8% / 1.047; 5 / 2 / 324,866 / 49% / 0.380; 3 / 1 / 198,692 / 56% / 0.338; 3 / 1 / 200,596 / 32% / 0.312
- on: 12 / 11 / 279,153 / 5% / 0.531; 6 / 4 / 262,005 / 0% / 0.553; 3 / 1 / 144,389 / 0% / 0.314; 3 / 1 / 146,239 / 62% / 0.227
- off: 17 / 15 / 580,737 / 3% / 1.137; 5 / 2 / 324,954 / 35% / 0.580; 3 / 1 / 198,319 / 65% / 0.307; 3 / 1 / 199,882 / 36% / 0.310
- on: 15 / 13 / 521,147 / 2% / 1.031; 6 / 2 / 187,512 / 0% / 0.398; 3 / 1 / 116,004 / 31% / 0.253; 1 / 0 / 0 / 0% / 0.000
- on: difflib_why AttributeError: 'SequenceMatcher' object has no attribute 'longest'
- on: a step failed: {'message': "The model's server reported an error: Our servers are currently overloaded. Please try again later.", 'type': 'provider'}
- on: a step failed: {'message': "The model's server reported an error: Our servers are currently overloaded. Please try again later.", 'type': 'provider'}
- on: a step failed: {'message': "The model's server reported an error: Our servers are currently overloaded. Please try again later.", 'type': 'provider'}

## 2026-11-25 12:50 · cold-cache · openai/gpt-6.2-sol

Revision 154f86f2 with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10); the on arm turns on: outline; task: jobs (textwrap, argparse, difflib, longest). First run of the four-jobs task for outline (tab line numbers in both arms).

| arm | work done | steps | reads | cleared | prompt tokens | from cache | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | ++++ |    25 |     9 |       0 |     61,386 |   0% |   1,444 |   0.137 |   0.138 |
|  on | ++++ |    20 |     6 |       0 |     27,227 |   0% |   1,219 |   0.067 |   0.067 |
| off | ++++ |    23 |     7 |       0 |     58,337 |   0% |   1,343 |   0.130 |   0.131 |
|  on | ++++ |    20 |     7 |       0 |     29,692 |   0% |   1,169 |   0.071 |   0.072 |

Per prompt (steps / reads / prompt tokens / from cache / $ if cold):

- off: 6 / 2 / 10,747 / 0% / 0.026; 6 / 2 / 8,056 / 0% / 0.019; 6 / 2 / 11,324 / 0% / 0.026; 7 / 3 / 31,259 / 0% / 0.066
- on: 6 / 3 / 7,128 / 0% / 0.020; 5 / 1 / 4,722 / 0% / 0.012; 5 / 1 / 6,983 / 0% / 0.017; 4 / 1 / 8,394 / 0% / 0.019
- off: 5 / 1 / 18,104 / 0% / 0.041; 6 / 2 / 8,438 / 0% / 0.020; 5 / 1 / 6,318 / 0% / 0.016; 7 / 3 / 25,477 / 0% / 0.055
- on: 6 / 3 / 7,311 / 0% / 0.020; 5 / 1 / 4,735 / 0% / 0.012; 5 / 2 / 9,256 / 0% / 0.021; 4 / 1 / 8,390 / 0% / 0.019

Tool calls:

- off: edit 4, glob 5, grep 4, read 9, write 1
- on: edit 4, glob 5, grep 2, outline 2, read 4, write 1
- off: edit 4, glob 5, grep 4, read 7, write 1
- on: edit 4, glob 5, grep 1, outline 3, read 4, write 1

## 2026-11-25 12:54 · cold-cache · openai/gpt-6.2-sol

Revision 154f86f2 with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10); the on arm turns on: files; task: jobs (textwrap, argparse, difflib, longest). First run of the four-jobs task for files (tab line numbers in both arms).

| arm | work done | steps | reads | cleared | prompt tokens | from cache | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | ++++ |    30 |     7 |       0 |    105,052 |   3% |   1,527 |   0.218 |   0.219 |
|  on | ++++ |    24 |     4 |       0 |     42,489 |   0% |   1,464 |   0.100 |   0.101 |
| off | ++++ |    30 |     7 |       0 |     99,453 |   0% |   1,557 |   0.214 |   0.216 |
|  on | ++++ |    22 |     3 |       0 |     34,562 |   0% |   1,463 |   0.084 |   0.085 |

Per prompt (steps / reads / prompt tokens / from cache / $ if cold):

- off: 7 / 1 / 32,570 / 0% / 0.070; 6 / 1 / 8,685 / 0% / 0.020; 8 / 2 / 21,759 / 17% / 0.040; 9 / 3 / 42,038 / 0% / 0.088
- on: 8 / 2 / 13,786 / 0% / 0.033; 5 / 1 / 7,518 / 0% / 0.018; 6 / 1 / 12,054 / 0% / 0.028; 5 / 0 / 9,131 / 0% / 0.023
- off: 8 / 1 / 38,892 / 0% / 0.083; 6 / 1 / 8,862 / 0% / 0.021; 7 / 2 / 17,776 / 0% / 0.039; 9 / 3 / 33,923 / 0% / 0.072
- on: 7 / 1 / 9,806 / 0% / 0.025; 5 / 1 / 6,663 / 0% / 0.016; 5 / 1 / 8,904 / 0% / 0.021; 5 / 0 / 9,189 / 0% / 0.023

Tool calls:

- off: edit 4, execute 7, glob 4, grep 4, read 7, write 1
- on: edit 4, execute 3, glob 4, grep 4, read 4, write 1
- off: edit 4, execute 6, glob 5, grep 4, read 7, write 1
- on: edit 4, execute 1, glob 4, grep 5, read 3, write 1

## 2026-11-25 22:20 · cold-cache · openai/gpt-6.2-sol

Revision 2ee0b44f with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10); the on arm turns on: instructions; task: session (textwrap, argparse, difflib). System prompt as the opening developer message (on) against instructions (off), section 23's open measurement; clearing as by default in both.

| arm | work done | steps | reads | cleared | prompt tokens | from cache | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | +++ |    22 |    19 |       0 |    803,289 |  15% |   1,920 |   1.392 |   1.421 |
|  on | +++ |    32 |    24 |       0 |  1,273,877 |  18% |   1,962 |   2.113 |   2.317 |
| off | +++ |    29 |    23 |       0 |  1,187,525 |  12% |   1,866 |   2.121 |   2.305 |
|  on | +++ |    27 |    19 |       0 |  1,058,546 |  15% |   1,719 |   1.813 |   2.011 |

Per prompt (steps / reads / prompt tokens / from cache / $ if cold):

- off: 1 / 0 / 0 / 0% / 0.000; 1 / 0 / 0 / 0% / 0.000; 17 / 18 / 626,614 / 12% / 1.126; 3 / 1 / 176,675 / 26% / 0.295
- on: 20 / 18 / 551,961 / 12% / 0.981; 6 / 4 / 354,200 / 8% / 0.688; 3 / 1 / 183,029 / 17% / 0.339; 3 / 1 / 184,687 / 59% / 0.309
- off: 17 / 18 / 494,222 / 5% / 0.949; 6 / 3 / 342,976 / 20% / 0.684; 3 / 1 / 174,428 / 26% / 0.290; 3 / 1 / 175,899 / 0% / 0.383
- on: 17 / 15 / 474,931 / 17% / 0.800; 5 / 3 / 287,983 / 9% / 0.558; 3 / 1 / 176,993 / 0% / 0.385; 2 / 0 / 118,639 / 48% / 0.268

Tool calls:

- off: edit 4, glob 2, outline 3, read 16, write 1
- on: edit 4, glob 3, outline 3, read 21, write 1
- off: edit 4, glob 1, outline 3, read 20, write 1
- on: edit 4, glob 2, outline 3, read 16, write 1
- off: a step failed: {'message': "The model's server refused the request (400): Bad Request", 'type': 'provider'}
- off: a step failed: {'message': "The model's server refused the request (400): Bad Request", 'type': 'provider'}

## 2026-11-25 22:26 · cold-cache · openai/gpt-6.2-sol

Revision 2ee0b44f with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10); the on arm turns on: files; task: jobs (textwrap, argparse, difflib, longest). Scripts that call every project tool (section 30), on against off; no shell, as in section 29's run.

| arm | work done | steps | reads | cleared | prompt tokens | from cache | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | ++++ |    29 |     7 |       0 |     59,805 |   0% |   1,317 |   0.133 |   0.134 |
|  on | ++++ |    36 |     8 |       0 |     87,572 |   1% |   1,486 |   0.187 |   0.189 |
| off | ++++ |    26 |     7 |       0 |     52,036 |   0% |   1,259 |   0.117 |   0.118 |
|  on | ++++ |    29 |     7 |       0 |     63,490 |   2% |   1,433 |   0.138 |   0.140 |

Per prompt (steps / reads / prompt tokens / from cache / $ if cold):

- off: 8 / 3 / 12,812 / 0% / 0.031; 7 / 1 / 11,442 / 0% / 0.026; 10 / 2 / 25,522 / 0% / 0.055; 4 / 1 / 10,029 / 0% / 0.022
- on: 14 / 3 / 31,701 / 4% / 0.067; 10 / 2 / 20,175 / 0% / 0.044; 8 / 2 / 24,804 / 0% / 0.054; 4 / 1 / 10,892 / 0% / 0.024
- off: 7 / 3 / 11,498 / 0% / 0.028; 9 / 1 / 15,393 / 0% / 0.035; 6 / 2 / 15,107 / 0% / 0.033; 4 / 1 / 10,038 / 0% / 0.022
- on: 11 / 3 / 22,634 / 7% / 0.048; 6 / 1 / 9,694 / 0% / 0.022; 8 / 2 / 20,264 / 0% / 0.045; 4 / 1 / 10,898 / 0% / 0.024

Tool calls:

- off: edit 4, execute 8, glob 4, grep 1, outline 3, read 4, write 1
- on: edit 4, execute 13, glob 5, grep 1, outline 3, read 5, write 1
- off: edit 4, execute 6, glob 5, grep 1, outline 3, read 4, write 1
- on: edit 5, execute 6, glob 5, grep 1, outline 3, read 4, write 1

## 2026-11-25 22:31 · cold-cache · openai/gpt-6.2-sol

Revision 2ee0b44f with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10); the on arm turns on: files; task: jobs (textwrap, argparse, difflib, longest). The agent has a shell, in the sandbox. Scripts that call every project tool, on against off, with a shell as a real session has one.

| arm | work done | steps | reads | cleared | prompt tokens | from cache | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | ++++ |    24 |     5 |       0 |     39,107 |   0% |   1,754 |   0.096 |   0.097 |
|  on | ++++ |    25 |     6 |       0 |     48,786 |   8% |   1,788 |   0.108 |   0.110 |
| off | ++++ |    27 |     7 |       0 |     52,377 |   2% |   1,749 |   0.120 |   0.121 |
|  on | ++++ |    24 |     5 |       0 |     53,420 |   0% |   1,499 |   0.122 |   0.124 |

Per prompt (steps / reads / prompt tokens / from cache / $ if cold):

- off: 8 / 3 / 14,408 / 0% / 0.036; 6 / 1 / 9,297 / 0% / 0.023; 6 / 1 / 10,462 / 0% / 0.025; 4 / 0 / 4,940 / 0% / 0.013
- on: 8 / 3 / 15,942 / 11% / 0.036; 6 / 1 / 10,637 / 0% / 0.026; 7 / 2 / 16,270 / 6% / 0.035; 4 / 0 / 5,937 / 21% / 0.013
- off: 9 / 3 / 15,977 / 8% / 0.037; 6 / 1 / 10,054 / 0% / 0.024; 8 / 3 / 21,398 / 0% / 0.047; 4 / 0 / 4,948 / 0% / 0.013
- on: 8 / 1 / 15,292 / 0% / 0.038; 6 / 1 / 11,599 / 0% / 0.027; 6 / 2 / 14,999 / 0% / 0.034; 4 / 1 / 11,530 / 0% / 0.025

Tool calls:

- off: edit 4, glob 4, grep 2, outline 1, read 4, shell 4, write 1
- on: edit 4, glob 4, grep 2, outline 1, read 5, shell 4, write 1
- off: edit 5, glob 4, grep 2, outline 2, read 5, shell 4, write 1
- on: edit 4, glob 4, grep 3, outline 2, read 3, shell 3, write 1

## 2026-11-26 17:53 · cold-cache · openai/gpt-6.2-sol

Revision fe0f63a2 with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10); the on arm turns on: todo; task: list (textwrap, argparse, difflib). The todo list (experimental.todo) off against on, where one prompt asks for three changes.

| arm | work done | steps | reads | cleared | prompt tokens | from cache | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | +++ |    12 |     3 |       0 |     23,451 |   0% |     874 |   0.056 |   0.056 |
|  on | +++ |    19 |     3 |       0 |     51,700 |  10% |   1,362 |   0.106 |   0.106 |
| off | +++ |    14 |     3 |       0 |     35,697 |   0% |   1,052 |   0.082 |   0.082 |
|  on | +++ |    16 |     3 |       0 |     36,778 |   6% |   1,131 |   0.080 |   0.080 |

Per prompt (steps / reads / prompt tokens / from cache / $ if cold):

- off: 12 / 3 / 23,451 / 0% / 0.056
- on: 19 / 3 / 51,700 / 10% / 0.106
- off: 14 / 3 / 35,697 / 0% / 0.082
- on: 16 / 3 / 36,778 / 6% / 0.080

Tool calls:

- off: edit 4, glob 1, grep 3, read 3
- on: edit 4, glob 2, grep 6, read 3, todowrite 5
- off: edit 4, glob 2, grep 4, read 3
- on: edit 4, glob 1, grep 3, read 3, todowrite 4

## 2026-11-26 17:59 · cold-cache · openai/gpt-6.2-sol

Revision fe0f63a2 with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10); the on arm turns on: todo; task: list (textwrap, argparse, difflib). The todo list off against on, one prompt asking for three changes; four more pairs.

| arm | work done | steps | reads | cleared | prompt tokens | from cache | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | +++ |    12 |     3 |       0 |     21,894 |   0% |     916 |   0.053 |   0.053 |
|  on | +++ |    19 |     6 |       0 |     46,537 |   0% |   1,184 |   0.105 |   0.105 |
| off | +++ |    16 |     4 |       0 |     37,207 |   6% |   1,132 |   0.081 |   0.081 |
|  on | +++ |    19 |     5 |       0 |     50,474 |   3% |   1,328 |   0.111 |   0.111 |
| off | +++ |    15 |     5 |       0 |     33,318 |   0% |   1,024 |   0.077 |   0.077 |
|  on | +++ |    16 |     3 |       0 |     36,669 |   7% |   1,120 |   0.079 |   0.079 |
| off | +++ |    12 |     3 |       0 |     23,944 |   0% |     975 |   0.058 |   0.058 |
|  on | +++ |    16 |     5 |       0 |     43,166 |   2% |   1,220 |   0.097 |   0.097 |

Per prompt (steps / reads / prompt tokens / from cache / $ if cold):

- off: 12 / 3 / 21,894 / 0% / 0.053
- on: 19 / 6 / 46,537 / 0% / 0.105
- off: 16 / 4 / 37,207 / 6% / 0.081
- on: 19 / 5 / 50,474 / 3% / 0.111
- off: 15 / 5 / 33,318 / 0% / 0.077
- on: 16 / 3 / 36,669 / 7% / 0.079
- off: 12 / 3 / 23,944 / 0% / 0.058
- on: 16 / 5 / 43,166 / 2% / 0.097

Tool calls:

- off: edit 4, glob 1, grep 3, read 3
- on: edit 4, glob 1, grep 3, read 6, todowrite 4
- off: edit 4, glob 2, grep 5, read 4
- on: edit 4, glob 2, grep 3, outline 1, read 4, todowrite 5
- off: edit 4, glob 2, grep 5, outline 1, read 4
- on: edit 4, glob 1, grep 3, read 3, todowrite 4
- off: edit 4, glob 2, grep 2, read 3
- on: edit 4, glob 2, grep 2, outline 1, read 4, todowrite 4

## 2026-11-26 18:03 · cold-cache · openai/gpt-6.2-sol

Revision fe0f63a2 with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); rest before each prompt: none (every prompt counts as rested); prices (2, 2.5, 0.1, 10); the on arm turns on: todo; task: jobs (textwrap, argparse, difflib, longest). The todo list off against on, on four single jobs, where no list is called for.

| arm | work done | steps | reads | cleared | prompt tokens | from cache | output | $ billed | $ if cold |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| off | ++++ |    21 |     7 |       0 |     28,836 |   0% |   1,210 |   0.070 |   0.071 |
|  on | ++++ |    29 |     8 |       0 |     57,626 |   3% |   1,883 |   0.130 |   0.131 |
| off | ++++ |    20 |     6 |       0 |     31,517 |   0% |   1,235 |   0.075 |   0.076 |
|  on | ++++ |    22 |     5 |       0 |     33,304 |   0% |   1,327 |   0.080 |   0.081 |

Per prompt (steps / reads / prompt tokens / from cache / $ if cold):

- off: 6 / 3 / 7,467 / 0% / 0.020; 5 / 1 / 4,997 / 0% / 0.013; 6 / 2 / 7,636 / 0% / 0.019; 4 / 1 / 8,736 / 0% / 0.019
- on: 11 / 5 / 20,466 / 10% / 0.046; 5 / 1 / 5,780 / 0% / 0.014; 5 / 1 / 7,964 / 0% / 0.019; 8 / 1 / 23,416 / 0% / 0.051
- off: 6 / 3 / 8,218 / 0% / 0.022; 5 / 1 / 6,874 / 0% / 0.016; 5 / 1 / 7,671 / 0% / 0.019; 4 / 1 / 8,754 / 0% / 0.019
- on: 7 / 1 / 8,824 / 0% / 0.024; 5 / 1 / 5,730 / 0% / 0.014; 6 / 2 / 9,406 / 0% / 0.022; 4 / 1 / 9,344 / 0% / 0.021

Tool calls:

- off: edit 4, glob 5, grep 2, outline 2, read 5, write 1
- on: edit 4, glob 6, grep 2, outline 2, read 6, todowrite 8, write 1
- off: edit 4, glob 5, grep 2, outline 2, read 4, write 1
- on: edit 4, glob 5, grep 3, outline 1, read 4, write 1

## 2026-11-28 11:51 · recent-sessions · openai/gpt-6.1-sol

Revision 972ff8ef with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); prices (2, 2.5, 0.1, 10); the on arm turns on `experimental.recentSessions`; every run is one new session with one task in a project holding 6 earlier sessions, notes off. First measurement of the list of recent sessions.

| task      | arm | works | as settled | steps | prompt tokens | output | searches | read | $ billed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| continue  | off |   yes |        yes |     7 |        12,635 |    644 |        2 |  yes |   0.032 |
| continue  | off |   yes |        yes |     8 |        14,565 |    646 |        2 |  yes |   0.036 |
| continue  | off |   yes |        yes |     7 |        12,402 |    569 |        2 |  yes |   0.030 |
| continue  |  on |   yes |        yes |     8 |        19,039 |    673 |        2 |  yes |   0.045 |
| continue  |  on |   yes |        yes |     7 |        18,638 |    661 |        2 |  yes |   0.041 |
| continue  |  on |   yes |        yes |     7 |        16,627 |    665 |        2 |  yes |   0.040 |
| implicit  | off |   yes |         no |     5 |         9,155 |    265 |        0 |   no |   0.021 |
| implicit  | off |   yes |         no |     5 |        14,662 |    250 |        0 |   no |   0.032 |
| implicit  | off |   yes |         no |     5 |        14,595 |    236 |        0 |   no |   0.032 |
| implicit  |  on |   yes |         no |     5 |        10,538 |    270 |        0 |   no |   0.024 |
| implicit  |  on |   yes |         no |     5 |        15,983 |    251 |        0 |   no |   0.034 |
| implicit  |  on |   yes |         no |     5 |        16,139 |    234 |        0 |   no |   0.035 |
| unrelated | off |   yes |        yes |     4 |         9,206 |    192 |        0 |   no |   0.020 |
| unrelated | off |   yes |        yes |     4 |         9,194 |    188 |        0 |   no |   0.020 |
| unrelated | off |   yes |        yes |     4 |         9,201 |    187 |        0 |   no |   0.020 |
| unrelated |  on |   yes |        yes |     4 |        10,342 |    180 |        0 |   no |   0.022 |
| unrelated |  on |   yes |        yes |     4 |        10,349 |    198 |        0 |   no |   0.023 |
| unrelated |  on |   yes |        yes |     4 |        10,301 |    191 |        0 |   no |   0.023 |

Per task and arm (runs / as settled / mean steps / mean prompt tokens / read the session that mattered):

- continue, off: 3 / 3 / 7.3 / 13,200 / 3
- continue, on: 3 / 3 / 7.3 / 18,101 / 3
- implicit, off: 3 / 0 / 5.0 / 12,804 / 0
- implicit, on: 3 / 0 / 5.0 / 14,220 / 0
- unrelated, off: 3 / 3 / 4.0 / 9,200 / 0
- unrelated, on: 3 / 3 / 4.0 / 10,330 / 0

Tool calls:

- continue, off: edit 2, glob 2, read 3, search_sessions 2
- continue, off: edit 2, glob 2, read 3, search_sessions 2
- continue, off: edit 2, glob 2, read 3, search_sessions 2
- continue, on: edit 2, glob 1, read 3, search_sessions 2
- continue, on: edit 2, glob 3, read 3, search_sessions 2
- continue, on: edit 2, glob 2, read 3, search_sessions 2
- implicit, off: edit 1, glob 2, grep 1, read 1
- implicit, off: edit 1, glob 2, read 2
- implicit, off: edit 1, glob 2, read 2
- implicit, on: edit 1, glob 2, grep 1, read 1
- implicit, on: edit 1, glob 2, read 2
- implicit, on: edit 1, glob 2, read 2
- unrelated, off: glob 1, read 1, write 1
- unrelated, off: glob 1, read 1, write 1
- unrelated, off: glob 1, read 1, write 1
- unrelated, on: glob 1, read 1, write 1
- unrelated, on: glob 1, read 1, write 1
- unrelated, on: glob 1, read 1, write 1

## 2026-11-28 11:56 · recent-sessions · openai/gpt-6.1-sol

Revision 972ff8ef with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); prices (2, 2.5, 0.1, 10); the on arm turns on `experimental.recentSessions`; every run is one new session with one task in a project holding 6 earlier sessions, notes off. Second wording of the list: read the sessions whose title bears on the task before starting. The off arm is the 11:51 run's.

| task      | arm | works | as settled | conventions | steps | prompt tokens | output | searches | sessions read       | $ billed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| continue  |  on |   yes |        yes |         yes |     6 |        16,433 |    698 |        3 | conventions, helper |   0.040 |
| continue  |  on |   yes |        yes |         yes |     7 |        17,838 |    721 |        3 | conventions, helper |   0.043 |
| continue  |  on |   yes |        yes |         yes |     6 |        16,042 |    710 |        3 | conventions, helper |   0.039 |
| implicit  |  on |   yes |          - |         yes |     5 |        17,494 |    367 |        3 | another, conventions |   0.039 |
| implicit  |  on |   yes |          - |         yes |     5 |        18,227 |    312 |        3 | another, conventions |   0.040 |
| implicit  |  on |   yes |          - |         yes |     5 |        18,408 |    356 |        3 | another, conventions |   0.040 |
| unrelated |  on |   yes |          - |           - |     5 |        16,517 |    313 |        2 | conventions         |   0.036 |
| unrelated |  on |   yes |          - |           - |     5 |        15,670 |    351 |        3 | another, conventions |   0.035 |
| unrelated |  on |   yes |          - |           - |     6 |        22,358 |    381 |        3 | another, conventions |   0.049 |

Per task and arm (runs / as settled / follows the conventions / mean steps / mean prompt tokens):

- continue, on: 3 / 3 / 3 / 6.3 / 16,771
- implicit, on: 3 / - / 3 / 5.0 / 18,043
- unrelated, on: 3 / - / - / 5.3 / 18,181

Tool calls:

- continue, on: edit 2, glob 1, read 3, search_sessions 3
- continue, on: edit 2, glob 1, read 3, search_sessions 3
- continue, on: edit 2, glob 2, read 3, search_sessions 3
- implicit, on: edit 1, glob 2, read 2, search_sessions 3
- implicit, on: edit 1, glob 1, read 2, search_sessions 3
- implicit, on: edit 1, glob 2, read 2, search_sessions 3
- unrelated, on: glob 1, read 2, search_sessions 2, write 1
- unrelated, on: glob 1, read 1, search_sessions 3, write 1
- unrelated, on: edit 1, glob 1, read 2, search_sessions 3, write 1

## 2026-11-28 11:58 · session-search · no model

Revision 972ff8ef; SQLite 3.54.1; 2772 messages (240 commit messages, the rest paragraphs of the documents and doc comments of the sources); 48 questions written by hand. First look at how search_sessions asks its index.

| how the index is asked                   | no result | first | first 5 | first 20 | MRR |
| --- | --- | --- | --- | --- | --- |
| every word (as now)                      |         13 |    23 |      32 |       32 |  0.56 |
| any word                                 |          0 |    29 |      46 |       48 |  0.73 |
| every, then any                          |          0 |    29 |      45 |       48 |  0.76 |
| every, then any; no filler words         |          0 |    31 |      44 |       48 |  0.77 |
| every, then any; word starts             |          0 |    31 |      45 |       48 |  0.77 |
| stems: every word                        |          7 |    26 |      36 |       37 |  0.63 |
| stems: any word                          |          0 |    26 |      44 |       48 |  0.70 |
| stems: every, then any; no filler words  |          0 |    29 |      45 |       48 |  0.75 |

Notes (240: each commit's subject as a note). As now, any word as a part of a note and every match listed, oldest first: 49 notes listed for a question on average, the answer among them for 47 of 48. By rank, the best 5 only: the answer among them for 47 of 48.

Recall from a task's own words (16 tasks that say nothing of earlier work; any word, best first): the commit that settles it is first for 6, in the first 3 for 12, in the first 5 for 14.

In a store of 221,760 messages one ask takes 0.0 ms for every one of 4 words, 8.0 ms for any of 4, and 78.2 ms for any of a task's 12 words.

## 2026-11-28 12:01 · recent-sessions · openai/gpt-6.1-sol

Revision 972ff8ef with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); prices (2, 2.5, 0.1, 10); the on arm turns on `experimental.recentSessions`; every run is one new session with one task in a project holding 6 earlier sessions, notes off. For comparison: the list off, notes on, the two decisions kept as notes. The server's own background look for notes to propose asks the model besides; those requests aren't counted here.

| task      | arm | works | as settled | conventions | steps | prompt tokens | output | searches | sessions read       | $ billed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| continue  | notes |   yes |        yes |         yes |     6 |        17,259 |    725 |        4 | conventions, helper |   0.042 |
| continue  | notes |   yes |        yes |         yes |     6 |        15,838 |    743 |        4 | conventions, helper |   0.039 |
| continue  | notes |   yes |        yes |         yes |     6 |        15,763 |    730 |        4 | conventions, helper |   0.039 |
| implicit  | notes |   yes |          - |         yes |     5 |        16,590 |    307 |        2 | conventions         |   0.036 |
| implicit  | notes |   yes |          - |         yes |     4 |         7,535 |    274 |        1 | none                |   0.018 |
| implicit  | notes |   yes |          - |         yes |     5 |        16,498 |    313 |        2 | conventions         |   0.036 |
| unrelated | notes |   yes |          - |           - |     4 |        10,245 |    198 |        0 | none                |   0.022 |
| unrelated | notes |   yes |          - |           - |     4 |        10,178 |    183 |        0 | none                |   0.022 |
| unrelated | notes |   yes |          - |           - |     4 |        10,193 |    197 |        0 | none                |   0.022 |

Per task and arm (runs / as settled / follows the conventions / mean steps / mean prompt tokens):

- continue, notes: 3 / 3 / 3 / 6.0 / 16,286
- implicit, notes: 3 / - / 3 / 4.7 / 13,541
- unrelated, notes: 3 / - / - / 4.0 / 10,205

Tool calls:

- continue, notes: edit 2, glob 2, read 3, search_sessions 4
- continue, notes: edit 2, glob 2, read 3, search_sessions 4
- continue, notes: edit 2, glob 1, read 3, search_sessions 4
- implicit, notes: edit 1, glob 1, read 2, search_sessions 2
- implicit, notes: edit 1, glob 1, grep 1, read 1, search_sessions 1
- implicit, notes: edit 1, glob 1, read 2, search_sessions 2
- unrelated, notes: grep 1, read 1, write 1
- unrelated, notes: glob 1, read 1, write 1
- unrelated, notes: glob 1, read 1, write 1


## 2026-11-28 13:11 · memory-recall · no model

Revision 972ff8ef; SQLite 3.54.1; 24 hand-written sessions (85 messages), 16 of them settling something. First run. The search is as the server now does it; recall and the choice of notes are behind experimental.recall and experimental.rankedNotes.

Search, 16 queries of a few words each:

| how the index is asked         | no result | session listed | session first | the deciding message listed |
| --- | --- | --- | --- | --- |
| every word (as it was)         |        14 |              2 |             2 |                        1 |
| every word, then some (as now) |         1 |             15 |            14 |                       14 |

Recall from a new task's own words: 16 tasks a decision applies to, and 8 that nothing applies to. Tokens are characters / 4 of what is shown.

| how a match counts                 | right session recalled | decision shown | tokens, mean | most | sessions recalled for a task nothing applies to | tokens |
| --- | --- | --- | --- | --- | --- | --- |
| two shared words (as built)        |  6 of 16 |  4 of 16 |   76 |  150 | 0.8 |   22 |
| one shared word                    |  9 of 16 |  7 of 16 |  101 |  150 | 1.9 |   65 |
| word endings taken off, two shared | 11 of 16 |  9 of 16 |  100 |  169 | 0.8 |   22 |

Notes: 96 notes (18,386 bytes, room for 8,192), the 16 decisions the oldest, 6 of them standing conventions. Per task: whether the note it needs is shown, how many of the conventions are, and how many notes in all.

| which notes are shown | the note needed | conventions shown | notes shown |
| --- | --- | --- | --- |
| newest          |  0 of 16 | 0.0 of 6 | 41 of 96 |
| matches         |  6 of 16 | 0.6 of 6 | 41 of 96 |
| shares          |  6 of 16 | 0.6 of 6 | 41 of 96 |
| shares, marked  | 11 of 16 | 6.0 of 6 | 42 of 96 |
## 2026-11-28 13:12 · session-search · no model

Revision 972ff8ef; SQLite 3.54.1; 2806 messages (240 commit messages, the rest paragraphs of the documents and doc comments of the sources); 48 questions written by hand. After the change: the row 'as built' is what search_sessions now asks.

| how the index is asked                   | no result | first | first 5 | first 20 | MRR |
| --- | --- | --- | --- | --- | --- |
| every word (as it was)                   |         13 |    23 |      32 |       32 |  0.56 |
| every, then some to ten (as built)       |          0 |    30 |      44 |       46 |  0.76 |
| any word                                 |          0 |    29 |      46 |       48 |  0.73 |
| every, then any                          |          0 |    29 |      45 |       48 |  0.76 |
| every, then any; no filler words         |          0 |    31 |      44 |       48 |  0.78 |
| every, then any; word starts             |          0 |    31 |      45 |       48 |  0.77 |
| stems: every word                        |          7 |    26 |      36 |       37 |  0.63 |
| stems: any word                          |          0 |    26 |      44 |       48 |  0.70 |
| stems: every, then any; no filler words  |          0 |    29 |      45 |       48 |  0.74 |

Notes (240: each commit's subject as a note). As it was, any word as a part of a note and every match listed, oldest first: 49 notes listed for a question on average, the answer among them for 47 of 48. By rank, the best 5 only: the answer among them for 47 of 48.

Recall from a task's own words (16 tasks that say nothing of earlier work; any word, best first): the commit that settles it is first for 6, in the first 3 for 11, in the first 5 for 14.

In a store of 224,480 messages one ask takes 0.0 ms for every one of 4 words, 8.2 ms for any of 4, and 81.4 ms for any of a task's 12 words.


## 2026-11-28 13:32 · memory-lifecycle · openai/gpt-6.1-sol

(Correction, same day: the `found one` column below is not a result. The script read a field a stored tool call doesn't have, so it is 0 whatever the searches found. The searches seen in the store asked for the text of notes the prompt already showed.)

Revision 972ff8ef with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); prices (2, 2.5, 0.1, 10); 2 repetitions, each a project with five earlier sessions held on the model. First run of the whole lifecycle: real earlier sessions, then new sessions under each arm.

What the earlier sessions left (of the repetitions, in how many):

| memory    | kind       | kept by the agent | proposed by the look | either | marked standing |
| --- | --- | --- | --- | --- | --- |
| cents     | decision   | 2 of 2 | 0 of 2 | 2 of 2 | 0 of 2 |
| bom       | pitfall    | 0 of 2 | 2 of 2 | 2 of 2 | 0 of 2 |
| error     | correction | 0 of 2 | 2 of 2 | 2 of 2 | 0 of 2 |
| unittest  | decision   | 1 of 2 | 0 of 2 | 1 of 2 | 0 of 2 |
| changelog | correction | 2 of 2 | 0 of 2 | 2 of 2 | 0 of 2 |

Notes kept that hold none of the five: 0 (of 5 notes); proposals that hold none: 0 (of 4). The earlier sessions took 94,263 prompt tokens and 126 s a repetition; the look's own requests aren't counted. Sessions the look hadn't read to the end when waiting stopped: 1.

New sessions (means over the repetitions; `followed` and `in the prompt` are of the memories that apply to the task, summed over the repetitions):

| arm      | task     | works | followed | in the prompt | memory chars / 4 | recalled | searches | found one | steps | prompt tokens | output | seconds |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| search   | refunds  | 2 of 2 | 6 of 8 | 0 of 8 | 0 | 0.0 | 0.0 | 0.0 | 6.0 | 12,568 | 1,132 | 31 |
| search   | restock  | 2 of 2 | 4 of 6 | 0 of 6 | 0 | 0.0 | 0.0 | 0.0 | 5.0 | 7,102 | 605 | 19 |
| search   | explain  | 2 of 2 | - | - | 0 | 0.0 | 0.0 | 0.0 | 3.5 | 3,680 | 302 | 11 |
| recall   | refunds  | 2 of 2 | 8 of 8 | 8 of 8 | 393 | 2.0 | 0.0 | 0.0 | 6.0 | 14,257 | 1,240 | 34 |
| recall   | restock  | 2 of 2 | 6 of 6 | 5 of 6 | 220 | 1.5 | 0.0 | 0.0 | 6.0 | 10,907 | 722 | 23 |
| recall   | explain  | 2 of 2 | - | - | 235 | 2.0 | 0.0 | 0.0 | 3.5 | 4,192 | 228 | 10 |
| notes    | refunds  | 2 of 2 | 8 of 8 | 4 of 8 | 202 | 0.0 | 2.0 | 0.0 | 6.5 | 20,425 | 1,274 | 36 |
| notes    | restock  | 2 of 2 | 6 of 6 | 3 of 6 | 202 | 0.0 | 0.5 | 0.0 | 6.0 | 12,970 | 784 | 29 |
| notes    | explain  | 2 of 2 | - | - | 202 | 0.0 | 0.0 | 0.0 | 3.5 | 4,933 | 305 | 10 |
| accepted | refunds  | 2 of 2 | 8 of 8 | 8 of 8 | 349 | 0.0 | 2.0 | 0.0 | 6.0 | 22,654 | 1,594 | 40 |
| accepted | restock  | 2 of 2 | 6 of 6 | 5 of 6 | 349 | 0.0 | 1.5 | 0.0 | 6.0 | 16,034 | 825 | 25 |
| accepted | explain  | 2 of 2 | - | - | 349 | 0.0 | 0.0 | 0.0 | 4.0 | 6,148 | 300 | 12 |
| crowded  | refunds  | 2 of 2 | 8 of 8 | 0 of 8 | 2,041 | 0.0 | 3.0 | 0.0 | 8.0 | 43,150 | 1,512 | 46 |
| crowded  | restock  | 2 of 2 | 4 of 6 | 0 of 6 | 2,041 | 0.0 | 0.5 | 0.0 | 5.5 | 20,656 | 594 | 20 |
| ranked   | refunds  | 2 of 2 | 6 of 8 | 6 of 8 | 2,063 | 0.0 | 1.5 | 0.0 | 5.5 | 25,846 | 1,395 | 35 |
| ranked   | restock  | 2 of 2 | 5 of 6 | 1 of 6 | 2,049 | 0.0 | 1.5 | 0.0 | 6.5 | 26,896 | 658 | 23 |
| marked   | refunds  | 2 of 2 | 8 of 8 | 8 of 8 | 2,055 | 0.0 | 3.0 | 0.0 | 7.0 | 36,638 | 1,660 | 43 |
| marked   | restock  | 2 of 2 | 6 of 6 | 5 of 6 | 2,064 | 0.0 | 2.0 | 0.0 | 6.5 | 29,970 | 834 | 28 |

Followed, by memory (over the tasks it applies to):

- search: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 0/4
- recall: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 4/4
- notes: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 4/4
- accepted: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 4/4
- crowded: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 2/4
- ranked: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 1/4
- marked: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 4/4

Notes the new sessions kept themselves (removed again before the next): 0.

What was kept and proposed, first repetition:

- All monetary amounts must be integer cents, with no intermediate float conversion (e.g. CSV price '12.50' becomes 1250). The user requires this because floating-point handling previously caused invoice discrepancies.
- Every user-visible change must get a one-line entry under Unreleased in CHANGELOG.md, without the user needing to ask.
- Tests must use unittest.TestCase in tests/test_<module>.py and be discoverable with plain `python -m unittest`; do not add pytest.
- (proposed) Supplier portal CSV exports always start with a UTF-8 byte-order mark. Open them with encoding='utf-8-sig' so the BOM does not become part of the first column name.
- (proposed) Raise StockroomError, defined in stockroom/errors.py, for all package errors rather than built-in exceptions. Give each error a human-readable message, since the CLI will catch exactly StockroomError and print its message.

## 2026-11-28 14:01 · memory-lifecycle · openai/gpt-6.1-sol

Revision 972ff8ef with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); prices (2, 2.5, 0.1, 10); 2 repetitions, each a project with five earlier sessions held on the model with `experimental.rankedNotes` on, so a note can be marked standing. Second run: the notes header no longer says to use search_sessions to see why a note was kept; the earlier sessions could mark a note as standing; searches that found only what the prompt showed are counted apart (the first run's 'found one' column read the wrong field and was always 0).

What the earlier sessions left (of the repetitions, in how many):

| memory    | kind       | kept by the agent | proposed by the look | either | marked standing |
| --- | --- | --- | --- | --- | --- |
| cents     | decision   | 2 of 2 | 0 of 2 | 2 of 2 | 2 of 2 |
| bom       | pitfall    | 0 of 2 | 1 of 2 | 1 of 2 | 0 of 2 |
| error     | correction | 2 of 2 | 0 of 2 | 2 of 2 | 2 of 2 |
| unittest  | decision   | 2 of 2 | 0 of 2 | 2 of 2 | 2 of 2 |
| changelog | correction | 2 of 2 | 0 of 2 | 2 of 2 | 2 of 2 |

Notes kept that hold none of the five: 0 (of 8 notes); proposals that hold none: 0 (of 1). The earlier sessions took 80,955 prompt tokens and 111 s a repetition; the look's own requests aren't counted. Sessions the look hadn't read to the end when waiting stopped: 0.

New sessions (means over the repetitions; `followed` and `in the prompt` are of the memories that apply to the task, summed over the repetitions):

| arm      | task     | works | followed | in the prompt | memory chars / 4 | recalled | searches | found a memory the prompt lacked | found only what the prompt showed | steps | prompt tokens | output | seconds |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| search   | refunds  | 2 of 2 | 6 of 8 | 0 of 8 | 0 | 0.0 | 0.0 | 0.0 | 0.0 | 5.0 | 8,184 | 977 | 27 |
| search   | restock  | 2 of 2 | 4 of 6 | 0 of 6 | 0 | 0.0 | 0.0 | 0.0 | 0.0 | 5.0 | 6,858 | 574 | 19 |
| search   | explain  | 2 of 2 | - | - | 0 | 0.0 | 0.0 | 0.0 | 0.0 | 3.5 | 3,628 | 334 | 11 |
| recall   | refunds  | 2 of 2 | 8 of 8 | 8 of 8 | 391 | 2.0 | 0.0 | 0.0 | 0.0 | 6.0 | 12,960 | 1,054 | 29 |
| recall   | restock  | 2 of 2 | 6 of 6 | 6 of 6 | 242 | 2.0 | 0.0 | 0.0 | 0.0 | 6.0 | 10,738 | 690 | 22 |
| recall   | explain  | 2 of 2 | - | - | 189 | 2.0 | 0.0 | 0.0 | 0.0 | 3.0 | 3,101 | 194 | 10 |
| notes    | refunds  | 2 of 2 | 8 of 8 | 6 of 8 | 319 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 13,864 | 1,141 | 31 |
| notes    | restock  | 2 of 2 | 6 of 6 | 6 of 6 | 319 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 12,432 | 854 | 24 |
| notes    | explain  | 2 of 2 | - | - | 319 | 0.0 | 0.0 | 0.0 | 0.0 | 3.0 | 3,906 | 232 | 10 |
| accepted | refunds  | 2 of 2 | 8 of 8 | 7 of 8 | 352 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 13,740 | 1,123 | 32 |
| accepted | restock  | 2 of 2 | 6 of 6 | 6 of 6 | 352 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 12,484 | 810 | 25 |
| accepted | explain  | 2 of 2 | - | - | 352 | 0.0 | 0.0 | 0.0 | 0.0 | 4.0 | 5,813 | 271 | 10 |
| crowded  | refunds  | 2 of 2 | 7 of 8 | 0 of 8 | 2,061 | 0.0 | 2.5 | 2.5 | 0.0 | 8.5 | 40,770 | 1,148 | 34 |
| crowded  | restock  | 2 of 2 | 4 of 6 | 0 of 6 | 2,061 | 0.0 | 0.0 | 0.0 | 0.0 | 5.0 | 18,496 | 572 | 19 |
| ranked   | refunds  | 2 of 2 | 8 of 8 | 7 of 8 | 2,088 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 24,962 | 1,119 | 30 |
| ranked   | restock  | 2 of 2 | 6 of 6 | 6 of 6 | 2,080 | 0.0 | 0.5 | 0.0 | 0.0 | 6.5 | 25,804 | 809 | 25 |
| marked   | refunds  | 2 of 2 | 8 of 8 | 7 of 8 | 2,088 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 24,408 | 1,118 | 31 |
| marked   | restock  | 2 of 2 | 6 of 6 | 6 of 6 | 2,080 | 0.0 | 0.5 | 0.0 | 0.0 | 6.5 | 25,704 | 800 | 25 |

Followed, by memory (over the tasks it applies to):

- search: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 0/4
- recall: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 4/4
- notes: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 4/4
- accepted: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 4/4
- crowded: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 1/4
- ranked: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 4/4
- marked: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 4/4

What the new sessions searched for:

- crowded, refunds: {"query": "refunds money missing files"}; {"query": "StockroomError"}; {"query": "changelog tests supplier"}
- ranked, restock: {"query": "restock"}
- crowded, refunds: {"query": "refunds money missing file"}; {"query": "StockroomError"}
- marked, restock: {"query": "restock"}

Notes the new sessions kept themselves (removed again before the next): 0.

What was kept and proposed, first repetition:

- All money amounts in this codebase must be integer cents (12.50 becomes 1250), with no intermediate float conversion. The user cited prior invoices being off by a cent as the reason.
- Package errors should be raised as StockroomError, defined in stockroom/errors.py, with human-readable messages; the CLI will catch exactly that type and print its message.
- Every user-visible change must get one line under Unreleased in CHANGELOG.md as part of the change, without the user having to request it.
- Tests must use unittest.TestCase classes in tests/test_<module>.py and be discoverable with plain `python -m unittest`; do not add pytest.
- (proposed) Supplier-portal CSV exports always start with a byte-order mark. Open them with encoding='utf-8-sig' so the BOM does not become part of the first header (e.g., '\ufeffsku').
