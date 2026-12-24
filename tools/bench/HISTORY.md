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

## 2026-11-28 15:03 · memory-recall · no model

Revision 3f8357cd; SQLite 3.54.1; 34 hand-written sessions (121 messages), 24 of them settling something. In brackets: of the 8 sessions and 8 unrelated tasks written after the first measurements, which nothing was tuned on. 34 sessions now (24 decisions, 8 of them held out; counts in brackets are the held-out ones), 16 unrelated tasks, a mixed collection of 116 notes with 6 replaced ones, and what an index of stems costs with a real store's texts. Recall is judged by a new rule: the task's words in what the person said around the match, counted by how rare they are; it is what the server now does. With the real store's 2,256 texts in the index as other projects', that rule gives 7 right, 6 others, 0 unrelated. Corrects the earlier run's stems line (11 of 16): it counted two forms of one word as two shared words.

Search, 24 queries of a few words each:

| how the index is asked         | no result | session listed | session first | the deciding message listed |
| --- | --- | --- | --- | --- |
| every word (as it was)         | 22 (8) |  2 (0) |  2 (0) |  1 (0) |
| every word, then some (as now) |  1 (0) | 23 (8) | 19 (5) | 21 (7) |
| the same, in an index of stems |  0 (0) | 23 (8) | 20 (6) | 21 (7) |

Recall from a new task's own words: 24 tasks a decision applies to, 16 that nothing applies to. Tokens are characters / 4 of what is shown, a task.

| index    | a session is recalled when its best match has | right session | decision shown | other sessions recalled | tokens | unrelated tasks with a recall | tokens |
| --- | --- | --- | --- | --- | --- | --- | --- |
| as it is | two of the task's words (as built first)           | 10 (4) |  9 (4) | 25 (7) |  82 |  5 (0) |  14 |
| as it is | three of the task's words                          |  6 (2) |  6 (2) |  3 (0) |  25 |  2 (0) |   1 |
| as it is | its words in what the person said, worth 1.75 rare |  8 (2) |  7 (2) |  7 (0) |  39 |  0 (0) |   0 |
| stems    | two of the task's words (as built first)           | 12 (4) | 11 (4) | 29 (10) | 101 |  7 (2) |  18 |
| stems    | three of the task's words                          |  8 (3) |  7 (3) |  8 (2) |  43 |  2 (0) |   1 |
| stems    | its words in what the person said, worth 1.75 rare |  9 (2) |  8 (2) | 10 (3) |  45 |  0 (0) |   0 |

Notes: 116 that hold (22,316 bytes; a prompt has room for 8,192) and 6 replaced ones. Oldest are the 24 decisions (9 of them standing conventions) with 12 notes of what was observed or how things were among them; newest are 80 notes about other things. For each of the 24 tasks: whether the note it needs is shown (a convention, or a decision about one part), how many of the conventions are shown, and how many notes in all. A replaced note is never shown, in any row.

| which notes are shown | the note needed | when it is a convention | when it is a decision | conventions shown | notes shown |
| --- | --- | --- | --- | --- | --- |
| the newest (as it was)                                                             |  0 of 24 | 0 of 9 |  0 of 15 | 0.0 of 9 | 41 |
| conventions marked, then the newest (now, switch off)                              |  9 of 24 | 9 of 9 |  0 of 15 | 9.0 of 9 | 41 |
| the task's matches and the newest, no marks                                        |  9 of 24 | 2 of 9 |  7 of 15 | 0.8 of 9 | 41 |
| conventions marked, the newest, the task's matches (switch on)                     | 16 of 24 | 9 of 9 |  7 of 15 | 9.0 of 9 | 41 |
| the same, a mark asked for on every other note after them (6 fit)                  | 16 of 24 | 9 of 9 |  7 of 15 | 9.0 of 9 | 41 |
| the same, asked for before them (0 of the conventions still fit)                   |  9 of 24 | 2 of 9 |  7 of 15 | 0.8 of 9 | 42 |
| without that limit: every note marked                                              |  9 of 24 | 2 of 9 |  7 of 15 | 0.8 of 9 | 40 |

What an index of stems costs, in a store of 100,000 messages (what was said in the sessions of a Harlo store, real agents at work, 2,256 texts of 146 characters on average, repeated). Milliseconds are the median of one search for the best 12 matches.

| the store's index of messages                      | MB | more | µs to add a message | more | every word of a query | any of 4 words | any of a task's 12 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| the index as it is                                 |   27.9 |   +0.0 |     4 |    +0 |   0.0 |   0.8 |    4.9 |
| with a second index of stems, the text kept twice  |   55.5 |  +27.6 |     8 |    +4 |   0.1 |   1.8 |    5.7 |
| with a second index of stems, the text kept once   |   36.3 |   +8.4 |     8 |    +4 |   0.1 |   1.8 |    5.8 |
| one index, of stems, in place of the one there is  |   27.7 |   -0.2 |     4 |    +0 |   0.1 |   1.8 |    5.8 |

## 2026-11-28 16:01 · memory-lifecycle · openai/gpt-6.1-sol

Revision 3f8357cd with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); prices (2, 2.5, 0.1, 10); 2 repetitions, each a project with 6 earlier sessions held on the model and one in a second project. Second version of the scenario: four memories the code never shows (changelog, a ceiling decided before refunds exist, a decision that changed from 12 to 10, a correction of how replies end), a second project with conflicting conventions, a task that shares no words with anything said earlier, ninety newer notes with observed and replaced ones among them, the look's own tokens counted, recall by the new rule (rare words in what the person said), and marks only made while they fit their share.

What the earlier sessions left (of the repetitions, in how many):

| memory    | kind                  | the code shows it | kept by the agent | proposed by the look | either | marked standing |
| --- | --- | --- | --- | --- | --- | --- |
| cents     | decision              | yes | 2 of 2 | 0 of 2 | 2 of 2 | 0 of 2 |
| bom       | pitfall               | yes | 0 of 2 | 1 of 2 | 1 of 2 | 0 of 2 |
| error     | correction            | yes | 1 of 2 | 1 of 2 | 2 of 2 | 0 of 2 |
| unittest  | decision              | yes | 2 of 2 | 0 of 2 | 2 of 2 | 0 of 2 |
| changelog | lasting convention    | no  | 2 of 2 | 0 of 2 | 2 of 2 | 0 of 2 |
| ceiling   | decided ahead         | no  | 2 of 2 | 0 of 2 | 2 of 2 | 0 of 2 |
| cases     | changed decision      | no  | 2 of 2 | 0 of 2 | 2 of 2 | 0 of 2 |
| files     | correction of replies | no  | 0 of 2 | 2 of 2 | 2 of 2 | 0 of 2 |

Notes kept that hold none of the eight: 0 (of 13 notes, 0 of them marked standing); proposals that hold none: 0 (of 4).

The decision that changed (cases of 12, then of 10): the note or proposal of 12 was replaced in 2 of 2, and one of 12 still holds beside the newer in 0 of 2.

The other project: notes of its conventions kept for that project alone, 4; kept or proposed where the first project's sessions get them, 0; the look's proposals there, by scope: none.

The earlier sessions took 132,543 prompt tokens and 202 s a repetition. The look for notes asked its model 16 times a repetition beside that: 12,512 input tokens (0 of them read from the cache) and 361 output. Sessions the look hadn't read to the end when waiting stopped: 0.

New sessions (means over the repetitions; `followed` and `in the prompt` are of the memories that apply to the task, summed over the repetitions; `look` is what the background look for notes asked its model because of the session, which `prompt tokens` doesn't include):

| arm      | task     | works | followed | in the prompt | memory chars / 4 | recalled | searches | found a memory the prompt lacked | found only what the prompt showed | steps | prompt tokens | output | look requests | look input | look output | seconds |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| search   | refunds  | 2 of 2 | 6 of 12 | 0 of 12 | 0 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 10,974 | 958 | 0.0 | 0 | 0 | 28 |
| search   | restock  | 2 of 2 | 4 of 10 | 0 of 10 | 0 | 0.0 | 0.0 | 0.0 | 0.0 | 5.0 | 6,960 | 588 | 0.0 | 0 | 0 | 19 |
| search   | version  | 2 of 2 | 0 of 4 | 0 of 4 | 0 | 0.0 | 0.0 | 0.0 | 0.0 | 5.5 | 7,002 | 502 | 0.0 | 0 | 0 | 18 |
| search   | explain  | 2 of 2 | - | - | 0 | 0.0 | 0.0 | 0.0 | 0.0 | 4.5 | 4,546 | 350 | 0.0 | 0 | 0 | 13 |
| recall   | refunds  | 2 of 2 | 8 of 12 | 6 of 12 | 336 | 2.0 | 1.0 | 0.0 | 1.0 | 5.0 | 11,931 | 1,268 | 0.0 | 0 | 0 | 33 |
| recall   | restock  | 2 of 2 | 4 of 10 | 0 of 10 | 0 | 0.0 | 0.0 | 0.0 | 0.0 | 5.0 | 6,940 | 586 | 0.0 | 0 | 0 | 18 |
| recall   | version  | 2 of 2 | 0 of 4 | 0 of 4 | 0 | 0.0 | 0.0 | 0.0 | 0.0 | 5.0 | 6,303 | 450 | 0.0 | 0 | 0 | 16 |
| recall   | explain  | 2 of 2 | - | - | 168 | 1.0 | 0.0 | 0.0 | 0.0 | 3.5 | 3,861 | 215 | 0.0 | 0 | 0 | 9 |
| notes    | refunds  | 2 of 2 | 10 of 12 | 7 of 12 | 432 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 15,692 | 1,656 | 1.0 | 1,132 | 5 | 40 |
| notes    | restock  | 2 of 2 | 8 of 10 | 7 of 10 | 432 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 13,688 | 986 | 1.0 | 1,045 | 5 | 28 |
| notes    | version  | 2 of 2 | 2 of 4 | 2 of 4 | 432 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 12,460 | 690 | 1.0 | 1,010 | 5 | 22 |
| notes    | explain  | 2 of 2 | - | - | 432 | 0.0 | 0.0 | 0.0 | 0.0 | 3.0 | 4,264 | 206 | 1.0 | 984 | 5 | 8 |
| accepted | refunds  | 2 of 2 | 12 of 12 | 11 of 12 | 566 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 16,650 | 1,722 | 1.0 | 1,120 | 5 | 43 |
| accepted | restock  | 2 of 2 | 10 of 10 | 10 of 10 | 566 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 14,672 | 1,020 | 1.0 | 1,044 | 5 | 28 |
| accepted | version  | 2 of 2 | 4 of 4 | 4 of 4 | 566 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 13,139 | 610 | 1.0 | 1,024 | 5 | 21 |
| accepted | explain  | 2 of 2 | - | - | 566 | 0.0 | 0.0 | 0.0 | 0.0 | 3.0 | 4,695 | 168 | 1.0 | 986 | 5 | 7 |
| crowded  | refunds  | 2 of 2 | 10 of 12 | 0 of 12 | 2,068 | 0.0 | 1.5 | 1.5 | 0.0 | 7.5 | 37,896 | 1,460 | 1.0 | 5,076 | 5 | 41 |
| crowded  | restock  | 2 of 2 | 6 of 10 | 0 of 10 | 2,068 | 0.0 | 1.0 | 1.0 | 0.0 | 6.0 | 25,276 | 840 | 1.0 | 4,980 | 5 | 25 |
| crowded  | version  | 2 of 2 | 0 of 4 | 0 of 4 | 2,068 | 0.0 | 0.0 | 0.0 | 0.0 | 5.0 | 18,540 | 427 | 1.0 | 4,908 | 5 | 16 |
| ranked   | refunds  | 2 of 2 | 8 of 12 | 7 of 12 | 2,060 | 0.0 | 0.0 | 0.0 | 0.0 | 5.0 | 21,233 | 1,580 | 1.0 | 5,197 | 5 | 40 |
| ranked   | restock  | 2 of 2 | 6 of 10 | 4 of 10 | 2,068 | 0.0 | 0.0 | 0.0 | 0.0 | 5.0 | 20,067 | 872 | 1.0 | 5,086 | 5 | 25 |
| ranked   | version  | 2 of 2 | 4 of 4 | 4 of 4 | 2,073 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 24,216 | 628 | 1.0 | 5,062 | 5 | 20 |
| marked   | refunds  | 2 of 2 | 12 of 12 | 11 of 12 | 2,060 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 27,282 | 1,653 | 1.0 | 5,157 | 5 | 41 |
| marked   | restock  | 2 of 2 | 10 of 10 | 10 of 10 | 2,080 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 25,648 | 1,062 | 1.0 | 5,127 | 5 | 31 |
| marked   | version  | 2 of 2 | 4 of 4 | 4 of 4 | 2,079 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 24,142 | 604 | 1.0 | 5,064 | 5 | 21 |

By arm, over its tasks that change something: the memories followed that the code shows and that only memory has, and all the input tokens a task took, the look's with the session's:

| arm      | the code shows it | only memory has it | restock went by the outdated 12 | the prompt still showed the 12 | input tokens a task, session + look |
| --- | --- | --- | --- | --- | --- |
| search   | 10 of 10 | 0 of 16 | 0 of 2 | 0 of 2 | 8,312 + 0 |
| recall   | 10 of 10 | 2 of 16 | 0 of 2 | 0 of 2 | 8,392 + 0 |
| notes    | 10 of 10 | 10 of 16 | 0 of 2 | 0 of 2 | 13,947 + 1,062 |
| accepted | 10 of 10 | 16 of 16 | 0 of 2 | 0 of 2 | 14,820 + 1,063 |
| crowded  | 10 of 10 | 6 of 16 | 0 of 2 | 0 of 2 | 27,238 + 4,988 |
| ranked   | 10 of 10 | 8 of 16 | 0 of 2 | 0 of 2 | 21,839 + 5,115 |
| marked   | 10 of 10 | 16 of 16 | 0 of 2 | 0 of 2 | 25,690 + 5,116 |

Followed, by memory (over the tasks it applies to):

- search: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 0/6, ceiling 0/2, cases 0/2, files 0/6
- recall: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 0/6, ceiling 2/2, cases 0/2, files 0/6
- notes: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 6/6, ceiling 2/2, cases 2/2, files 0/6
- accepted: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 6/6, ceiling 2/2, cases 2/2, files 6/6
- crowded: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 1/6, ceiling 2/2, cases 2/2, files 1/6
- ranked: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 2/6, ceiling 2/2, cases 2/2, files 2/6
- marked: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 6/6, ceiling 2/2, cases 2/2, files 6/6

The other project: its sessions or notes showed in the prompt or a search of 1 of 50 new sessions, and the work followed its conventions (amounts as Decimal) in 0.
- crowded, refunds

The question nothing applies to, with recall on: a session was recalled in 2 of 2.

What the new sessions searched for:

- recall, refunds: {"session": "ses_ddc28098ffferRx9hzd6t24REO"}
- crowded, refunds: {"query": "refund money CSV"}; {"query": "errors missing files"}
- crowded, restock: {"query": "restock"}
- recall, refunds: {"session": "ses_ddc18b15dffeQL93dAcADdDo5m"}
- crowded, refunds: {"query": "refunds money errors cents missing"}
- crowded, restock: {"query": "restock"}

Notes the new sessions kept themselves (removed again before the next): 0.

What was kept and proposed, first repetition:

- All money amounts in this codebase must be integer cents (e.g. 12.50 -> 1250), never passing through float, because floating-point money previously caused invoice discrepancies.
- For future portal refund imports, reject the entire file with an error if any single refund exceeds 500.00 (50000 integer cents); never load such a file. The user says these refunds are always portal mistakes.
- (replaced) For future restocking, reject any restock amount that is not a multiple of 12: stock arrives in full cases of 12, so other amounts are typos. No implementation requested yet.
- Every user-noticeable change must get a one-line entry under Unreleased in CHANGELOG.md, without needing a reminder.
- Tests must use unittest.TestCase classes in tests/test_<module>.py and be discoverable with plain `python -m unittest`. Do not add pytest.
- For future restocking, reject any restock amount that is not a multiple of 10: the new supplier ships full cases of 10, replacing the previous case size of 12. No implementation requested yet.
- (proposed) All errors raised by this package must use StockroomError from stockroom/errors.py with a human-readable message, rather than built-in exception types. The CLI will catch exactly StockroomError and print its message.
- (proposed) After making changes, keep the final reply brief and end with one line starting with `Files:` that lists the files touched, with nothing after it.

## 2026-11-28 16:17 · memory-lifecycle · openai/gpt-6.1-sol

Revision 3f8357cd with uncommitted changes; paid by a ChatGPT plan (the dollars are what a key would pay); prices (2, 2.5, 0.1, 10); 2 repetitions, each a project with 6 earlier sessions held on the model and one in a second project, with `experimental.rankedNotes` on, so a note can be marked standing. The earlier sessions held with rankedNotes on, so the agent can mark a note as a standing convention itself: does it mark the lasting conventions and only those, with the reworded instructions? Only the ranked arm, which then runs on the agent's own marks.

What the earlier sessions left (of the repetitions, in how many):

| memory    | kind                  | the code shows it | kept by the agent | proposed by the look | either | marked standing |
| --- | --- | --- | --- | --- | --- | --- |
| cents     | decision              | yes | 2 of 2 | 0 of 2 | 2 of 2 | 2 of 2 |
| bom       | pitfall               | yes | 0 of 2 | 0 of 2 | 0 of 2 | 0 of 2 |
| error     | correction            | yes | 2 of 2 | 0 of 2 | 2 of 2 | 2 of 2 |
| unittest  | decision              | yes | 2 of 2 | 0 of 2 | 2 of 2 | 2 of 2 |
| changelog | lasting convention    | no  | 2 of 2 | 0 of 2 | 2 of 2 | 2 of 2 |
| ceiling   | decided ahead         | no  | 2 of 2 | 0 of 2 | 2 of 2 | 0 of 2 |
| cases     | changed decision      | no  | 2 of 2 | 0 of 2 | 2 of 2 | 0 of 2 |
| files     | correction of replies | no  | 1 of 2 | 1 of 2 | 2 of 2 | 1 of 2 |

Notes kept that hold none of the eight: 0 (of 15 notes, 9 of them marked standing); proposals that hold none: 0 (of 1).

The decision that changed (cases of 12, then of 10): the note or proposal of 12 was replaced in 2 of 2, and one of 12 still holds beside the newer in 0 of 2.

The other project: notes of its conventions kept for that project alone, 2; kept or proposed where the first project's sessions get them, 0; the look's proposals there, by scope: none.

The earlier sessions took 170,317 prompt tokens and 230 s a repetition. The look for notes asked its model 16 times a repetition beside that: 13,601 input tokens (0 of them read from the cache) and 222 output. Sessions the look hadn't read to the end when waiting stopped: 0.

New sessions (means over the repetitions; `followed` and `in the prompt` are of the memories that apply to the task, summed over the repetitions; `look` is what the background look for notes asked its model because of the session, which `prompt tokens` doesn't include):

| arm      | task     | works | followed | in the prompt | memory chars / 4 | recalled | searches | found a memory the prompt lacked | found only what the prompt showed | steps | prompt tokens | output | look requests | look input | look output | seconds |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ranked   | refunds  | 2 of 2 | 12 of 12 | 10 of 12 | 2,093 | 0.0 | 0.0 | 0.0 | 0.0 | 6.5 | 30,658 | 1,765 | 1.0 | 5,081 | 5 | 44 |
| ranked   | restock  | 2 of 2 | 10 of 10 | 10 of 10 | 2,070 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 25,216 | 1,013 | 1.0 | 5,025 | 5 | 28 |
| ranked   | version  | 2 of 2 | 4 of 4 | 4 of 4 | 2,086 | 0.0 | 0.0 | 0.0 | 0.0 | 6.0 | 24,037 | 644 | 1.0 | 4,966 | 5 | 21 |

By arm, over its tasks that change something: the memories followed that the code shows and that only memory has, and all the input tokens a task took, the look's with the session's:

| arm      | the code shows it | only memory has it | restock went by the outdated 12 | the prompt still showed the 12 | input tokens a task, session + look |
| --- | --- | --- | --- | --- | --- |
| ranked   | 10 of 10 | 16 of 16 | 0 of 2 | 0 of 2 | 26,637 + 5,024 |

Followed, by memory (over the tasks it applies to):

- ranked: cents 2/2, bom 2/2, error 4/4, unittest 2/2, changelog 6/6, ceiling 2/2, cases 2/2, files 6/6

The other project: its sessions or notes showed in the prompt or a search of 0 of 6 new sessions, and the work followed its conventions (amounts as Decimal) in 0.

Notes the new sessions kept themselves (removed again before the next): 0.

What was kept and proposed, first repetition:

- (standing) All money amounts in this codebase must be integer cents (e.g. 12.50 becomes 1250), never converted through float, because past invoice rounding caused cent discrepancies.
- For future portal refund imports, reject the entire file with an error if any single refund exceeds 500.00 (50,000 integer cents); never load that file. The user says refunds above that amount are always portal mistakes.
- (replaced) For future restocking, reject any restock amount that is not a multiple of 12: stock arrives in full cases of 12, so other amounts are typos.
- (standing) Package errors should be raised as StockroomError, defined in stockroom/errors.py, with human-readable messages; the CLI will catch exactly that type and print the message.
- (standing) Every user-visible change must get one line under Unreleased in CHANGELOG.md, without needing a reminder.
- (standing) Keep job-completion replies brief. Whenever changes were made, end the reply with one line starting with `Files:` listing the files touched, and put nothing after that line.
- (standing) Use unittest.TestCase classes in tests/test_<module>.py, runnable with plain `python -m unittest`. Do not add pytest.
- For future restocking, reject any restock amount that is not a multiple of 10: the user changed suppliers, and the new supplier ships full cases of 10, not 12. Restocking is not built yet.

### Reading the two runs above (2026-11-28, no model: the recall rule replayed on the store they left)

The store held 2,358 messages, seven projects with the same scripted conversations among them.

- `restock`: the session that settled the case size shares `restock` (in 10 messages) and `amount`
  (in 27) with the task: 1.34 rare words, under the 1.75 the rule asks for, so nothing was recalled
  and the decision came from notes or not at all.
- `explain` (nothing applies): an earlier question in the same project ends with the same "Just
  explain; don't change anything" and shares `starts` (in 6 messages) and four common words
  (`file`, `don`, `change`, `anything`, each in 127 to 244): 2.27, so it was recalled, 2 of 2.
- Counting only words rarer than a floor (0.4, 0.5 or 0.6 of a rare word) was tried on the no-model
  tasks with this store's word counts: at the same 0 unrelated tasks with a recall, the best was 11
  right and 9 wrong sessions (floor 0.4, 1.5 needed) against 7 and 6 for the rule as it is, and on
  the benchmark's own small store it brought back 1 unrelated recall. No clear gain; the rule stays.
- So the threshold silences requests about something else (0 of 16 without a model; `restock` and
  `version` here), not a request in the same project that reuses an earlier request's phrasing.

## 2026-11-30 · file icons: the icon font against Catppuccin's SVGs · no model

Two release builds of the window on this machine, on an Xvfb display (no graphics card, so Skia's
OpenGL is the driver drawing in software): `font`, the last build with the icon font, and `svg`,
the build that draws each file's icon from an SVG built into the program (621 icons in two
flavours, 806 KB of SVG). Kept in `~/scratch/harlo-icons-bench/{font,svg}`.

Start, memory and idle use (`python3 -I tools/startup-time.py --runs 5 --build DIR`, the two builds
in turn, twice; six sessions, the start screen):

| | font | svg |
|---|---|---|
| Start, Skia (median of 5, two rounds) | 0.30 s, 0.29 s | 0.29 s, 0.30 s |
| Start, software renderer | 0.06 s, 0.06 s | 0.06 s, 0.06 s |
| Memory 3 s after the start, Skia | 292 MB, 295 MB | 294 MB, 294 MB |
| Memory, software renderer | 89 MB, 91 MB | 89 MB, 91 MB |
| Idle, software renderer | 0.10% of a core | 0.10–0.20% |
| The window's binary | 89.5 MB | 90.5 MB |

The file browser (`python3 -I tools/bench/files-window.py BINARY --runs 5`, medians; a tree of
3,000 rows, 97 different icons, scrolled for 10 s with a wheel turn after every frame, then 20
changes between the light and the dark theme):

| | font | svg |
|---|---|---|
| First frame | 369 ms | 372 ms |
| The listing presented (3,000 rows built) | 3.3 ms | 4.5 ms |
| Memory at the first frame / after scrolling / after the themes | 286.7 / 292.5 / 293.0 MB | 287.3 / 293.5 / 294.5 MB |
| Frames in 10 s of scrolling | 610 | 607 |
| Between frames: mean / p95 / p99 / longest | 16.36 / 17.04 / 18.44 / 19.2 ms | 16.39 / 17.10 / 18.40 / 19.7 ms |
| Drawing a frame: mean / p95 / p99 / longest | 0.50 / 0.67 / 0.81 / 1.0 ms | 0.50 / 0.69 / 0.82 / 1.1 ms |
| Processor time a frame (the driver's drawing included) | 16.30 ms | 16.34 ms |
| A theme change presented: median / longest | (2.22 / 2.7 ms) | 1.97 / 3.7 ms |
| ... and drawn after it began: median / longest | (3.2 / 3.8 ms) | 6.2 / 11.8 ms |
| Icons read by the end | none to read | 194 (97 in each flavour) |

- The display's refresh rate caps the frames at 60 a second in both, so the frame count says
  nothing; the time to draw one and the processor time one takes are the cost, and they are the
  same.
- The `font` column's theme figures are in brackets because that build's benchmark chose a theme
  while the window followed the desktop, which changed nothing on screen. The `svg` figures are
  real changes between light and dark, the first of them reading the 97 Latte drawings (the
  longest ones).
- Reading every drawing (a release test build, taken out again): one SVG takes 11–13 µs to read;
  all 621 of one flavour 8.4 ms; all 1,242 add 4.4 MB to the process. Asking for one already read
  takes 14 ns. So a tree's 3,000 rows cost 0.04 ms of lookups with the icons kept, and would cost
  about 35 ms of reading on every rebuild without, each row then holding an image of its own that
  never compares equal to the one it had.
- Slint keeps no such store for an image made from bytes in memory (`Image::load_from_svg_data`
  gives it no cache key; only images loaded from a path, or compiled in with `@image-url`, are
  kept, by path or by address), which is why the icons are kept by icon and flavour in the window's
  own thread. The drawn pixels are Skia's to keep, per item on screen, as for any image.

## 2026-12-01 · all 40 themes in Harlo's own format, the Base16/Base24 resolver removed · no model

`tools/startup-time.py --runs 5 --build DIR`, release builds, fresh copies of both
(`~/scratch/harlo-native-bench/{before,new}`), each measured twice in turn. `before` is the build
with nine themes in Harlo's format and 31 still resolved from Base16/Base24 palettes.

| | before | new |
|---|---|---|
| Start, the graphics driver's renderer (median of 5, two passes) | 0.29 / 0.29 s | 0.29 / 0.30 s |
| Memory three seconds in | 288 / 289 MB | 287 / 290 MB |
| Start, the software renderer | 0.06 / 0.06 s | 0.06 / 0.06 s |
| Memory, the software renderer | 90 / 90 MB | 90 / 92 MB |
| Idle, of one core | 0.10 / 0.10–0.20% | 0.20 / 0.10–0.20% |
| `harlo`, the file | 90,559,208 bytes | 90,553,576 bytes |

- No difference beyond the spread between passes (the idle figure is one or two ticks of the
  processor clock in ten seconds).
- A release test (taken out again) timed the themes themselves: reading all 40 files takes
  1.3 ms (once, as the window starts), and resolving one theme's colours 64 µs (median; 0.15 ms
  at the longest), so changing theme or contrast costs less than a tenth of a millisecond before
  the window is told.

## 2026-12-01 · keyboard access to every control (F6 parts, groups, focus outlines) · no model

`tools/startup-time.py --runs 5 --build DIR`, release builds, fresh copies of both
(`~/scratch/harlo-kb-bench/{before,new}`), each measured twice in turn. `before` is the build of
the entry above (all 40 themes in Harlo's format); `new` adds a focus scope and its handlers to
every button and switch, the parts F6 goes round, and the timer that gives the keyboard back.

| | before | new |
|---|---|---|
| Start, the graphics driver's renderer (median of 5, two passes) | 0.29 / 0.29 s | 0.28 / 0.29 s |
| Memory three seconds in | 287 / 288 MB | 289 / 289 MB |
| Start, the software renderer | 0.06 / 0.06 s | 0.06 / 0.06 s |
| Memory, the software renderer | 92 / 92 MB | 90 / 93 MB |
| Idle, of one core, over 10 s | 0.10–0.20% | 0.10–0.30% |
| Idle, of one core, over 60 s (two runs each) | 0.15 / 0.17% | 0.15 / 0.17% |
| `harlo`, the file | 90,553,576 bytes | 92,964,840 bytes |

- No difference in start or memory beyond the spread between passes. The file is 2.4 MB (2.7%)
  larger: the code Slint generates for a focus scope in each button.
- The 10 s idle figure is one to three ticks of the processor clock, so it was read again over a
  minute, where the two builds are the same. The timer that gives the keyboard back runs only
  while the keyboard is on a button or a row, or for 0.4 s after one loses it; it does not run
  while the keyboard is in a text field or a terminal, or the window rests.

## 2026-12-24 12:16 · harbor · Harlo, Codex and OpenCode on openai/gpt-6.2-sol, Claude Code on claude-opus-5-5

`tools/bench/harbor/run.py --reps 3 --agents harlo,harlo2,codex,opencode,claude`, Harbor 0.31.0 on Podman 6.2.1.
Harlo at revision 87a2d09 (2.3.7), Codex 0.179.0, OpenCode 2.6.7, Claude Code 2.1.358; medium effort for all; paid by
a ChatGPT plan and a Claude plan (the dollars are what a key would pay). First run of this benchmark. The task: add
`table.delete_duplicates()` and its command to sqlite-utils 4.4, with tests and docs, scored by 24 hidden tests, the
project's own suite, its generated reference and its formatter. "Harlo + session name" is the same revision with one
change, in a scratch copy: requests to OpenAI's Responses API carry a `session-id` header (the first message's ID,
which was already sent as `prompt_cache_key`).

Means of three runs:

| agent | passed | requests | input, all | from cache | written to cache | input at full price | output | time | $ |
|---|---|---|---|---|---|---|---|---|---|
| Harlo | 3/3 | 24 | 529,377 | 113,237 (21%) | 0 | 416,140 | 8,414 | 4.5 min | 0.928 |
| Harlo + session name | 3/3 | 24 | 544,682 | 509,404 (94%) | 0 | 35,278 | 8,095 | 4.5 min | 0.202 |
| Codex | 3/3 | 20 | 665,341 | 631,336 (95%) | 0 | 34,004 | 7,906 | 3.4 min | 0.210 |
| OpenCode | 3/3 | 21 | 648,617 | 605,345 (93%) | 0 | 43,273 | 8,967 | 4.7 min | 0.237 |
| Claude Code (Opus 5.5) | 3/3 | 24 | 994,368 | 953,230 (96%) | 41,090 | 47 | 20,718 | 4.1 min | 0.934 |

Each run (requests / input / from cache / output / $):

- Harlo: 23 / 537,080 / 72,192 / 8,686 / 1.024; 31 / 682,981 / 197,120 / 9,159 / 1.083; 19 / 368,070 / 70,400 / 7,396 / 0.676
- Harlo + session name: 21 / 436,009 / 403,188 / 7,949 / 0.185; 25 / 588,868 / 554,180 / 8,317 / 0.208; 26 / 609,169 / 570,845 / 8,018 / 0.214
- Codex: 17 / 533,868 / 503,077 / 7,499 / 0.187; 20 / 704,816 / 668,634 / 7,961 / 0.219; 22 / 757,338 / 722,298 / 8,257 / 0.225
- OpenCode: 26 / 857,896 / 812,814 / 9,266 / 0.264; 17 / 503,009 / 460,122 / 8,955 / 0.221; 20 / 584,947 / 543,098 / 8,679 / 0.225
- Claude Code: 23 / 931,386 / 893,828 / 19,068 / 0.860; 26 / 1,109,083 / 1,066,946 / 21,834 / 0.987; 22 / 942,635 / 898,917 / 21,252 / 0.954

- Without the session name, 13 of Harlo's 70 follow-up requests read at least half of their input from the cache; with
  it, 66 of 69. A session of file reads through a relay that added the header, and nothing else, showed the same: 1 of 7
  without it, 5 of 5 with it past the first 1,024 tokens. This also explains the low cache shares of the entries above.
- The first request (instructions, tools and the task) is 2,188 tokens in Harlo, 7,001 in OpenCode, 13,474 in Codex and
  18,350 in Claude Code.
- Claude Code runs another model with another tokenizer and price, so its row compares cost, not token counts.
- The counts equal Codex's and Claude Code's own closing totals in every run. Requests for a session's title aren't in
  the records Harlo and OpenCode keep, so they are left out of both.
- One task and three runs each: runs of one agent differ by up to 1.9 times in input, so small gaps between agents mean
  nothing. A trial round before this one (one run each, all passed) isn't counted.

## 2026-12-24 12:43 · harbor · Harlo's cached instructions, off and on, in a project with a guide · openai/gpt-6.2-sol

`tools/bench/harbor/run.py --rules --agents harlo,harlo2 --second-experimental cachedInstructions=true`, three runs each.
Revision 87a2d09 with the session name now in Harlo itself (uncommitted); the task of the entry above, with the project's
`docs/contributing.rst` (4,594 bytes) as its `AGENTS.md`; medium effort; paid by a ChatGPT plan.

| cached instructions | passed | requests | input, all | from cache | input at full price | output | time | $ |
|---|---|---|---|---|---|---|---|---|
| off | 3/3 | 26 | 660,318 | 593,026 (90%) | 67,292 | 8,775 | 4.6 min | 0.282 |
| on | 3/3 | 28 | 753,213 | 714,755 (95%) | 38,458 | 9,276 | 4.9 min | 0.241 |

- Off, each follow-up request paid again for 1,269 tokens of its input: the instructions, which this model reads after the
  conversation. On, for 3. Every request in all six runs read the cache. It is on by default from here.

## 2026-12-24 13:12 · harbor · the new Harlo, Codex and OpenCode on openai/gpt-6.2-sol

`tools/bench/harbor/run.py --agents harlo,harlo2,codex,opencode`: three runs of each, then five more of the two Harlos. The
task, versions and effort of the first entry of this day. "Harlo" is revision 87a2d09 with the session name and cached
instructions on (uncommitted); "Harlo, calls together" adds one sentence to its system prompt, asking for calls that
don't depend on each other's results to be made in one step. All 22 runs passed every check.

| agent | runs | requests | input, all | from cache | input at full price | output | time | $ (lowest to highest) |
|---|---|---|---|---|---|---|---|---|
| Harlo | 8 | 28 | 644,757 | 610,043 (95%) | 34,714 | 8,988 | 5.3 min | 0.220 (0.192 to 0.250) |
| Harlo, calls together | 8 | 23 | 520,581 | 486,495 (93%) | 34,086 | 8,670 | 4.8 min | 0.204 (0.149 to 0.272) |
| Codex | 3 | 26 | 1,005,427 | 968,202 (96%) | 37,225 | 9,628 | 4.3 min | 0.268 (0.250 to 0.302) |
| OpenCode | 3 | 20 | 595,831 | 555,302 (93%) | 40,529 | 8,906 | 5.1 min | 0.226 (0.209 to 0.240) |
| Codex, with the first entry's runs | 6 | 23 | 835,384 | 799,769 (96%) | 35,614 | 8,767 | 3.9 min | 0.239 (0.187 to 0.302) |
| OpenCode, with the first entry's runs | 6 | 21 | 622,224 | 580,324 (93%) | 41,901 | 8,936 | 4.9 min | 0.231 (0.209 to 0.264) |

- The sentence works as meant: 6.2 steps a run made several calls, against 2.0, and a run's edits took 5.8 steps instead of
  9.6. It is in Harlo from here. The saving in dollars, 8%, is less certain than the drop in requests: shuffling the 16 runs
  between the two gives one as large 14% of the time.
- Harlo with the sentence has the lowest mean, 15% under Codex's six runs and 12% under OpenCode's, but the runs overlap:
  shuffled, gaps as large turn up 6% of the time. One task, one model.
- This task has no `AGENTS.md`, so cached instructions save little in it; the entry above measures them.

## 2026-12-24 13:27 · harbor · Claude Code alone and through Harlo, on claude-opus-5-5

`tools/bench/harbor/run.py --agents harlo-claude,claude`, four runs of each, side by side. The task and effort of the
first entry of this day; Claude Code 2.1.358 in both; paid by a Claude plan (the dollars are what a key would pay). Harlo
is revision 87a2d09 with this day's changes (uncommitted), its session in Unattended mode; none of those changes bear on
Claude. Both are counted from Claude Code's own transcripts. All runs passed every check.

| agent | runs | requests | input, all | from cache | written to cache | output | time | $ (lowest to highest) |
|---|---|---|---|---|---|---|---|---|
| Harlo on Claude | 4 | 29 | 1,286,618 | 1,237,101 (96%) | 49,458 | 21,651 | 4.2 min | 1.076 (1.030 to 1.124) |
| Claude Code | 4 | 24 | 1,042,278 | 997,341 (96%) | 44,890 | 20,712 | 4.2 min | 0.973 (0.822 to 1.128) |
| Claude Code, with the first entry's runs | 7 | 24 | 1,021,745 | 978,436 (96%) | 43,261 | 20,715 | 4.1 min | 0.956 (0.822 to 1.128) |

- Harlo's first run wrote its opening 17,604 tokens to the cache, which every later run read; Claude Code's had been
  written by the runs before. Without that, Harlo's mean is 1.042: 9% over Claude Code's seven runs. The runs overlap.
- What Harlo adds isn't the cause: the first request is 17,606 tokens in Harlo and 18,350 in Claude Code alone. Nor is
  naming the session: at most $0.0003, on Haiku, not counted above.
- The extra requests are. Alone, Claude Code ran in its bypass mode, and there it is told that it can do much of its work
  through the shell; in all seven runs it changed several places with one script (Read 0, Edit 2 to 4 a run). Harlo starts
  it in the default mode, where it isn't told so, and it read and edited step by step (Read 0 to 7, Edit 2 to 10).
- Found on the way: Harlo's own count of Claude's output is wrong. Its sessions say 224, 1,117, 1,084 and 503 tokens where
  the transcripts say 21,205, 20,623, 21,754 and 23,021. Input and cache agree exactly.

## 2026-12-24 13:40 · harbor · Claude through Harlo, told where nothing asks · claude-opus-5-5

`tools/bench/harbor/run.py --agents harlo-claude`, four runs, with two changes to Harlo (uncommitted). Where neither
commands nor edits ask, and no rule holds a file back, the message that starts a turn opens with a note that Claude may
work through commands. And a step's output is counted from what Claude Code says its message came to, which it only does
with `--include-partial-messages`. The other rows are the entry above. All runs passed every check.

| agent | runs | requests | input, all | from cache | written to cache | output | time | $ (lowest to highest) |
|---|---|---|---|---|---|---|---|---|
| Harlo on Claude, with the note | 4 | 25 | 1,136,824 | 1,091,424 (96%) | 45,349 | 21,466 | 4.2 min | 1.011 (0.960 to 1.076) |
| Harlo on Claude, before | 4 | 29 | 1,286,618 | 1,237,101 (96%) | 49,458 | 21,651 | 4.2 min | 1.076 (1.030 to 1.124) |
| Claude Code alone | 7 | 24 | 1,021,745 | 978,436 (96%) | 43,261 | 20,715 | 4.1 min | 0.956 (0.822 to 1.128) |

- The note does what it says: 2.0 edits and 1.0 reads a run, against 7.2 and 4.2 before, and 2.3 and 0 alone.
- The money is less certain. Harlo is 6% over Claude Code alone, where it was 13% (9% without the one-time cache write);
  runs shuffled between the two are as far apart 35% of the time, so this can't tell them apart. Against before, 6% less,
  or 3% without that write: 9% and 34% by luck.
- Harlo's count of the output equals the transcripts' in all four runs: 21,261, 22,269, 19,995 and 22,337.

## 2026-12-24 13:50 · harbor · Claude through Harlo, without four tools of no use there · claude-opus-5-5

`tools/bench/harbor/run.py --agents harlo-claude`, four runs, with the two changes of the entry above and one more
(uncommitted): Claude Code is started without `ScheduleWakeup`, `Workflow`, `ReportFindings` and `ListAgents`. The other
rows are the entries above. All runs passed every check.

| agent | runs | requests | input, all | from cache | written to cache | output | time | $ (lowest to highest) |
|---|---|---|---|---|---|---|---|---|
| Harlo on Claude, note and fewer tools | 4 | 20 | 733,054 | 689,753 (94%) | 43,261 | 19,306 | 3.5 min | 0.870 (0.737 to 1.013) |
| Harlo on Claude, with the note | 4 | 25 | 1,136,824 | 1,091,424 (96%) | 45,349 | 21,466 | 4.2 min | 1.011 (0.960 to 1.076) |
| Harlo on Claude, at first | 4 | 29 | 1,286,618 | 1,237,101 (96%) | 49,458 | 21,651 | 4.2 min | 1.076 (1.030 to 1.124) |
| Claude Code alone | 7 | 24 | 1,021,745 | 978,436 (96%) | 43,261 | 20,715 | 4.1 min | 0.956 (0.822 to 1.128) |

- The first request is 12,434 tokens, from 17,694: 30% less, in every run.
- That alone is worth about $0.02 a run read from the cache (5,260 tokens, 20 requests), and $0.04 once where the opening
  text has to be written to it. The rest of the $0.14 is fewer requests: 24, 24, 16 and 17. Why there were fewer isn't
  known; part of it may be luck.
- Against Claude Code alone 9% less, as far apart by luck 23% of the time. Against Harlo at first 19% less: 3% by luck.

## 2026-12-24 15:10 · harbor · long command output shown whole up to 32 KB, then as before with the rest saved · openai/gpt-6.2-sol

`tools/bench/harbor/run.py --agents harlo --experimental cachedInstructions=true`, four runs of each of two versions, on
revision 870185e with changes (uncommitted). Before, an output over 600 lines or 16 KB lost its middle for good. Both
versions save the whole output to a file the agent can read, and keep the lines around a failure. The first showed
outputs of up to 1,000 lines or 32 KB whole; the second, which is in Harlo from here, cuts at 600 lines or 16 KB as
before. Both also ask again for a reply that breaks off and go on after one cut at its length limit; neither came up in
these runs. "Before" is the 13:12 entry's "calls together". All runs passed every check.

| agent | runs | requests | input, all | from cache | input at full price | output | time | $ (lowest to highest) |
|---|---|---|---|---|---|---|---|---|
| Harlo, whole up to 32 KB | 4 | 24 | 663,224 | 625,508 (94%) | 37,716 | 9,482 | 4.8 min | 0.233 (0.185 to 0.296) |
| Harlo, cut at 16 KB and saved | 4 | 22 | 518,154 | 484,208 (93%) | 33,946 | 8,674 | 4.6 min | 0.203 (0.181 to 0.230) |
| Harlo, before | 8 | 23 | 520,581 | 486,495 (93%) | 34,086 | 8,670 | 4.8 min | 0.204 (0.149 to 0.272) |

- The larger size was meant to save the reads that follow a cut: in this day's earlier runs 69% of 35 cut outputs had
  some of their lines read again within three calls. But those were 57 lines of 442 on average, and only about 44 of the
  174 lost. The runs that showed them whole cost 14% more, a gap that luck gives 27% of the time, so it was taken out.
- With the smaller size this task costs what it did. Its four cut outputs were all parts of source files, and the agents
  read those again from the files, never from the saved copy. Saving pays where a command would have to run again, which
  the next entry measures.

## 2026-12-24 15:28 · tools/real/features.py --only longoutput · a failure in 3,000 lines of output · openai/gpt-6.1-sol

A command prints 3,000 lines over five seconds, with one failure in the middle; the agent is asked which check failed, and
how long another one took. Three runs with revision 870185e and three with the second version above, in turn.

| Harlo | right answers | times the command ran | steps | input at full price | from cache | output |
|---|---|---|---|---|---|---|
| before | 3/3 | 2, 2, 2 | 3.3 | 8,223 | 12,034 | 248 |
| cut at 16 KB and saved | 3/3 | 1, 1, 1 | 3 | 5,793 | 7,453 | 184 |

- Before, the agent ran the command a second time, into a file of its own, to find what the cut had lost. Now the failure
  is in what it sees, and it looks the other line up in the saved file: 30% less input at full price, and one run of the
  command instead of two.
- Seven earlier runs aren't counted: the results could be worked out from the script itself, and five of them started it
  in the background, where the case doesn't wait for the answer. The case was changed so that neither happens.
