# Computational models of memory and review scheduling

Reference papers on computational memory models and algorithmic review scheduling. The FSRS/SuperMemo/Anki lineage is excluded and lives in `../fsrs/`. Empirical cognitive psychology lives in `../cognitive/`.

**Conventions.** Each paper is `<firstauthor><year>-<slug>.pdf`, with a `pdftotext` copy beside it as `.txt`. Web essays are in `web/` as Markdown, with the source URL and fetch date at the top. Companion code is shallow-cloned into `../../src/paper-code/<name>/` and has not been built or run. "Lead only" means no free copy could be fetched; the full citation and DOI are given instead. Some leads have free copies on hosts that block automated download (PMC, eScholarship, Springer, ACM DL, MDPI); these are marked "free copy exists, fetch blocked". All files were fetched 2026-11-10, except nine PDFs supplied by the project owner the same day (noted per entry).

**Datasets.** None were downloaded here; `corpus/data/` owns them. Each entry notes the dataset it uses and whether it is public. A consolidated list is at the end.

## Most promising ideas (pointer list)

1. **Content-aware recall prediction.** Use the card's text and the user's history on *semantically similar* cards, not just this card's own history.
   - KARL (§4); Randazzo's essay and the "Formalizing memory models" interface (`web/`); LM-KT (Srivastava 2021); word-complexity features (Zaidi 2020).
   - LLM-KT papers: Lee 2024, CLST, Norris 2025.
   - Caveat: specialised KT beats LLMs once data exists (Bhattacharyya 2026).
2. **Cold-start priors from the item, not the learner.** Initial difficulty or decay comes from population data or text.
   - van der Velde 2021/2024 (§2); zero-shot LLM KT (Lee & Park 2026); LLM difficulty prediction (Lee 2024, SMART/Scarlatos 2025); per-user word complexity (Gooding 2022).
3. **Related-item interference and transfer as learned temporal cross-effects.**
   - HawkesKT (lead plus code), PSI-KT (prerequisite graph with OU forgetting), RKT, DAS3H (§6).
   - Pelánek 2019 on item similarity; LECTOR (LLM confusion term, §4); orthographic-interference lead (Liu 2025 JML).
4. **Response latency as a strength signal**, beyond a 4-button grade.
   - Groningen rate-of-forgetting model (van Rijn 2009, Sense 2018/2021, Wilschut 2021; §2); ARTS (Mettler 2011/2014/2016).
   - Math Garden speed-accuracy scoring (Klinkenberg 2011); LPKT answer-time gates.
5. **Multi-timescale or multi-store memory state** instead of a single stability number.
   - MCM (Mozer 2009); Memory Chain Model (Murre 2013); Ebisu v3 half-life ensembles; Schill 2026 SBD (adds "brittleness"); ROKAN (lead, ODE on MCM).
   - Power laws can arise from heterogeneity alone: Murre & Chessa 2011, Kornell & Bjork 2025.
6. **Efficiency objectives** (learning gain per second, under a time budget) instead of a fixed target retention.
   - Pavlik & Anderson 2004/2008; Eglington & Pavlik 2020 (§2); Khajah 2014 (threshold heuristics near-optimal); Cao 2025 (lead, time-constrained human data); Wang 2026 (daily allocation control model).
7. **Principled many-item scheduling theory.**
   - MEMORIZE's closed form, intensity ∝ (1 − p) (Tabibian 2019); the Leitner queueing network's sustainable new-card rate (Reddy 2016); Novikoff 2012.
   - Greedy submodular selection with guarantees (Hunziker 2019); restless-bandit index policies for "N cards, K slots" (Zhang & Frazier 2021).
8. **Per-card Bayesian posteriors and cheap online updates**, which suit an offline-first Rust core.
   - Ebisu (code); Elo-family fact practice (Pelánek 2016/2017); PSI-KT variational personalisation; Nioche 2021's online inference plus planning.
9. **Theory-constrained or equation-discovering neural models.** Interpretable models that still beat black boxes.
   - PsyINN (Shen 2024), SPsyINN (lead), automated discovery of symbolic laws (Liu 2024); LKT feature search (Pavlik 2021); Mozer & Lindsey's "theory matters" chapter.
10. **Evaluation under scheduler-induced selection bias.** Prerequisite for knowing a new model is really better.
    - Pelánek 2016 on data-collection bias; Schill 2026's Lucas critique; Kannan & Ravi 2026; Liu 2026 on rapid repetitions; doubly robust debiasing (Zhan 2026); invariant learning (I-Mem 2026).
    - Off-policy evaluation pitfalls (Mandel 2014, Doroudi 2017); Pelánek 2015/2018 on metrics; Gervet 2020 on model class versus data size.
    - Gold standard: an RCT (Upadhyay 2020) or MEMORIZE's natural experiment.
11. **Be sceptical of RL-on-a-simulator.** Policies inherit the simulator's memory model, and LLM "students" forget far too little.
    - Reddy 2017; Doroudi 2019 review (lead); Wang 2026 *Simulating human memory with LMs*; Yuan 2026; DRL-SRS (Xiao 2024) as the typical pattern.
12. **Reminder content as a recovering bandit:** Yancey & Settles 2020 (Duolingo; picks which notification template to send, not when).
13. **LLM card authoring works poorly for long-term value.** Models cannot predict which prompts will last.
    - Memory Machines (Kirkby & Matuschak 2026); SMART mnemonics (Balepur 2024: stated preferences ≠ learning); Matuschak's notes.

---

## 1. Memory models from cognitive science

- **Anderson & Schooler (1991).** "Reflections of the environment in memory." *Psychological Science* 2(6):396–408. DOI 10.1111/j.1467-9280.1991.tb00174.x.
  - Local: `anderson1991-reflections-environment-memory.pdf` (from a course-site copy).
  - Data: NYT headlines, child-directed speech and email logs. These are environmental statistics, not review logs.
  - The rational-analysis basis of ACT-R base-level learning. The odds that an item will be needed again follow power laws in frequency, recency and spacing, and memory mirrors those statistics. This motivates power-law, sum-of-traces activation models.
- **Pavlik & Anderson (2003).** "An ACT-R model of the spacing effect." ICCM 2003.
  - Local: `pavlik2003-actr-model-spacing-effect.pdf` (gwern.net mirror of the act-r.psy.cmu.edu file).
  - The key ACT-R spacing modification: each trace's decay rate depends on the item's activation at the moment of practice. Practising while activation is still high produces fast-decaying traces, which is how the model produces the spacing effect.
- **Pavlik & Anderson (2005).** "Practice and forgetting effects on vocabulary memory: An activation-based model of the spacing effect." *Cognitive Science* 29:559–586. DOI 10.1207/s15516709cog0000_14.
  - **Lead only.** The 2003 ICCM paper above is the short version.
  - The full journal model, fitted to Japanese–English vocabulary.
- **Pavlik & Anderson (2004).** "An ACT-R model of memory applied to finding the optimal schedule of practice." ICCM 2004 (abstract).
  - Local: `pavlik2004-actr-optimal-schedule-iccm.pdf`.
- **Pavlik & Anderson (2008).** "Using a model to compute the optimal schedule of practice." *JEP: Applied* 14(2):101–117. DOI 10.1037/1076-898X.14.2.101.
  - Local: `pavlik2008-optimal-schedule-of-practice.pdf` (supplied by the project owner 2026-11-10; published version). The ICCM 2004 abstract above is the short version.
  - Schedules the item that maximises **learning gain per second of practice time**, using the ACT-R spacing model. This beat a flashcard heuristic in a lab vocabulary study. It is the canonical "efficiency" objective, as opposed to the "keep retention ≥ R" objective.
- **Mozer, Pashler, Cepeda, Lindsey & Vul (2009).** "Predicting the optimal spacing of study: A multiscale context model of memory" (MCM). NIPS 22.
  - Local: `mozer2009-multiscale-context-model.pdf` (author copy on Cepeda's York page).
  - Memory is a bank of leaky integrators with time constants on a geometric ladder. A review boosts each integrator in proportion to its current prediction error, which yields power-law forgetting and spacing effects with few free parameters. It predicts optimal spacing from forgetting data alone. It is the theoretical core of DASH[MCM] and a strong candidate for a cheap multi-timescale state.
- **Lindsey, Shroyer, Pashler & Mozer (2014).** "Improving students' long-term knowledge retention through personalized review." *Psychological Science* 25(3):639–647. DOI 10.1177/0956797613504302.
  - Local: `lindsey2014-personalized-review-dash.pdf` (published version, from a third-party mirror; the author copy on Mozer's page was unreachable).
  - Data: a semester of middle-school Spanish, not public.
  - **DASH** (Difficulty, Ability, Study History): a logistic model of student ability, item difficulty, and correct/attempt counts in expanding time windows, with variants motivated by MCM and ACT-R. It is trained across students and deployed in a classroom. Personalised review gave +16.5% retention over massed study and +10% over one-size-fits-all spacing. It is the ancestor of DAS3H and of srs-benchmark's DASH baselines.
- **Lindsey, Mozer, Cepeda & Pashler (2009).** "Optimizing memory retention with cognitive models." ICCM 2009.
  - Local: `lindsey2009-optimizing-retention-cognitive-models.pdf`.
  - Compares the optimal spacing predicted by ACT-R and by MCM. The two models disagree, which shows that the model choice drives the schedule.
- **Murre, Chessa & Meeter (2013).** "A mathematical model of forgetting and amnesia" (Memory Chain Model). *Frontiers in Psychology* 4:76.
  - Local: `murre2013-memory-chain-model-forgetting-amnesia.pdf`.
  - Memory is a chain of stores. Each store decays exponentially and feeds the next, slower store, until the trace is lost. This gives closed-form retention curves for one, two or more stores, an alternative multi-store state with interpretable parameters.
- **Murre & Chessa (2011).** "Power laws from individual differences in learning and forgetting: mathematical analyses." *Psychonomic Bulletin & Review* 18:592–597. DOI 10.3758/s13423-011-0076-y.
  - Local: `murre2011-power-laws-individual-differences.pdf` (supplied by the project owner 2026-11-10; published version, open access).
  - Averaging exponential forgetting over heterogeneous learners or items yields a power law. This bears on whether per-card curves should be exponential while the pooled curve is a power law, as in FSRS's design choice.
- **Kornell & Bjork (2025).** "Why empirical forgetting curves deviate from actual forgetting rates: A distribution model of forgetting." *Behavioral Sciences* 15(7):924. DOI 10.3390/bs15070924.
  - Local: `kornell2025-distribution-model-forgetting.pdf` (supplied by the project owner 2026-11-10; published version, open access). Not indexed in `../cognitive/`.
  - The same theme as Murre & Chessa: a distribution of item strengths makes the aggregate curve misrepresent individual decay.
- **Raaijmakers (2003).** "Spacing and repetition effects in human memory: application of the SAM model." *Cognitive Science* 27(3):431–452. DOI 10.1207/s15516709cog2703_5.
  - **Lead only.**
  - SAM plus contextual drift: encoding-variability and study-phase-retrieval account of spacing. Pavlik & Anderson (2005) compare against it.
- **Raaijmakers & Shiffrin (1981).** "Search of associative memory." *Psychological Review* 88(2):93–134. DOI 10.1037/0033-295X.88.2.93.
  - **Lead only.**
  - The original SAM. It matters for scheduling only through the 2003 spacing extension and through cue-overload and interference among similar items.
- **Staddon, Chelaru & Higa (2002).** "Habituation, memory and the brain: the dynamics of interval timing." *Behavioural Processes* 57:71–88. DOI 10.1016/S0376-6357(02)00006-2.
  - **Lead only.**
  - The multiple-time-scale (MTS) cascaded-integrator habituation model, one of MCM's two parents.
- **Walsh, Gluck, Gunzelmann, Jastrzembski, Krusmark, Myung, Pitt & Zhou (2018).** "Mechanisms underlying the spacing effect in learning: A comparison of three computational models." *JEP: General* 147(9). DOI 10.1037/xge0000416.
  - Also: Walsh et al. (2018), "Evaluating the theoretic adequacy and applied potential of computational models of the spacing effect," *Cognitive Science* 42(S3):644–691, DOI 10.1111/cogs.12602.
  - **Leads only.**
  - The **Predictive Performance Equation (PPE)**, from the Air Force Research Lab. Of the three models compared, it alone captures spacing-accelerated *relearning*. It is used in LKT as a feature.

## 2. Adaptive fact-learning systems built on memory models

- **van Rijn, van Maanen & van Woudenberg (2009).** "Passing the test: Improving learning gains by balancing spacing and testing effects." ICCM 2009.
  - Local: `vanrijn2009-balancing-spacing-testing-actr.pdf`.
  - The Groningen "SlimStampen"/MemoryLab model is ACT-R activation with a per-item, per-learner **rate of forgetting α**. It is updated online from accuracy *and response latency*: the observed RT is inverted through ACT-R's latency equation. The item is re-presented when predicted activation nears a threshold.
- **Sense, Meijer & van Rijn (2018).** "Exploration of the rate of forgetting as a domain-specific individual differences measure." *Frontiers in Education* 3:112.
  - Local: `sense2018-rate-of-forgetting-individual-differences.pdf`.
  - Companion to Sense et al. (2016) (*TopiCS* 8:305–321, DOI 10.1111/tops.12183, lead only).
  - A learner's α is stable over time within a material type but differs across materials. This argues for per-deck learner parameters.
- **Sense, van der Velde & van Rijn (2021).** "Predicting university students' exam performance using a model-based adaptive fact-learning system." *Journal of Learning Analytics* 8(3):155–169.
  - Local: `sense2021-exam-prediction-adaptive-fact-learning.pdf`.
  - The model's α predicts exam outcomes weeks later, which validates a memory parameter outside the training app.
- **Wilschut, Sense, … van Rijn (2021).** "Benefits of adaptive learning transfer from typing-based learning to speech-based learning." *Frontiers in AI* 4:780131.
  - Local: `wilschut2021-adaptive-learning-typing-to-speech.pdf`.
  - The RT-driven α model works with spoken responses. RT is a usable signal beyond typed answers.
- **van der Velde, Sense, Borst & van Rijn (2021).** "Alleviating the cold start problem in adaptive learning using data-driven difficulty estimates." *Computational Brain & Behavior* 4:231–249. DOI 10.1007/s42113-021-00101-6.
  - Local: `vandervelde2021-cold-start-difficulty-estimates.pdf` (CC-BY).
  - Initialises α from item history, learner history, or both. This improves learning.
- **van der Velde, Sense, Borst & van Rijn (2024).** "Large-scale evaluation of cold-start mitigation in adaptive fact learning: Knowing 'what' matters more than knowing 'who'." *UMUAI* 34:1467–1491. DOI 10.1007/s11257-024-09401-5.
  - Local: `vandervelde2024-cold-start-what-vs-who.pdf` (supplied by the project owner 2026-11-10; published version, CC-BY).
  - Data: about 100M trials from a commercial deployment. Not public (data-processing agreement between the publisher Noordhoff and the University of Groningen); analysis code at https://osf.io/379sb/.
  - Item-difficulty priors beat learner priors for new cards. This applies directly to shared decks.
- **Mettler, Massey & Kellman (2011).** "Improving adaptive learning technology through the use of response times." CogSci 2011.
  - Local: `mettler2011-response-times-adaptive-learning.pdf`.
- **Mettler, Massey & Kellman (2016).** "A comparison of adaptive and fixed schedules of practice." *JEP: General* 145(7):897–917.
  - Local: `mettler2016-adaptive-vs-fixed-schedules-arts.pdf`.
- **Mettler & Kellman (2014).** "Adaptive response-time-based category sequencing in perceptual learning." *Vision Research* 99:111–123.
  - Local: `mettler2014-adaptive-perceptual-learning-arts.pdf`.
  - Covers the three ARTS papers above.
  - ARTS (Adaptive Response-Time-based Sequencing) gives each item a priority score from accuracy and RT. Intervals expand as answers get faster, and items are retired by fluency criteria. It beat fixed expanding schedules in matched-time comparisons. It is a scheduler that is not built on a probability model, and a reference for using RT as a strength signal.
- **Eglington & Pavlik (2020).** "Optimizing practice scheduling requires quantitative tracking of individual item performance." *npj Science of Learning* 5:15.
  - Local: `eglington2020-optimizing-practice-scheduling-npj.pdf`.
  - Data: lab and Mechanical Turk experiments.
  - Schedules by **expected efficiency** (gain per unit time) from a fitted logistic model, with item- and person-level tracking. Practising items at a moderate recall probability, not a high one, was best: up to 40% more items recalled than fixed spacing. This is evidence that a ~90% target retention may be inefficient for acquisition.
- Further Groningen and PPE leads (free preprints exist; PsyArXiv and Wiley fetch blocked):
  - Sense & van Rijn (2022), "Optimizing fact-learning with a response-latency-based adaptive system," PsyArXiv, doi 10.31234/osf.io/chpgv.
  - van der Velde et al. (2024) preprint, PsyArXiv z3vtn.
  - Wilschut, Sense & van Rijn (2023/2024), "Speaking to remember: Model-based adaptive vocabulary learning using automatic speech recognition," *Computer Speech & Language* 84:101578, PsyArXiv e5j6x.
  - Sense, Wood, Collins et al. (2021), "Cognition-enhanced machine learning for better predictions with limited data," *Topics in Cognitive Science*, DOI 10.1111/tops.12574. Injects PPE-model features into ML for small-data prediction.

## 3. Learned forgetting models from review logs

- **Settles & Meeder (2016).** "A trainable spaced repetition model for language learning" (Half-Life Regression, HLR). ACL 2016.
  - Local: `settles2016-half-life-regression.pdf`.
  - Code: `../../src/paper-code/halflife-regression/` (Duolingo). Code only; the 13M-trace dataset is on Harvard Dataverse, doi:10.7910/DVN/N8XJME, and is **public**.
  - p = 2^(−Δ/h), with log h a linear function of features: counts of correct and incorrect answers and lexeme-tag indicators. It is trained on Duolingo practice logs and cut errors versus Leitner and Pimsleur in production. It is the baseline for feature-based, regression-trained forgetting models.
- **Settles, Brust, Gustafson, Hagiwara & Madnani (2018).** "Second Language Acquisition Modeling." BEA workshop 2018 (SLAM shared task overview).
  - Local: `settles2018-slam-shared-task.pdf`.
  - Data: Duolingo SLAM dataset, **public** (Harvard Dataverse, doi:10.7910/DVN/8SWHNO).
  - Token-level error prediction across 3 language tracks. The winning systems were RNNs and gradient-boosted trees using rich features.
- **Rich, Osborn Popp, Halpern, Rothe & Gureckis (2018).** "Modeling second-language learning from a psychological perspective." BEA 2018.
  - Local: `rich2018-slam-psychological-perspective.pdf` (NSF PAR copy).
  - A SLAM entry that adds psychologically motivated features: spacing, lag and practice history. A useful negative and positive list of which memory features help a GBDT.
- **Zaidi, Caines, Moore, Buttery & Rice (2020).** "Adaptive forgetting curves for spaced repetition language learning." AIED 2020 (short).
  - Local: `zaidi2020-adaptive-forgetting-curves.pdf`.
  - Data: Cambridge English vocabulary platform, not public.
  - Extends HLR-style forgetting curves with linguistic features of the word. **Word complexity** is highly informative and can be learned by a neural model. An early "content features predict decay" result.
- **Fasiha, Ebisu** (2017–present). Bayesian recall-probability library. No paper; the README is the technical write-up.
  - Code: `../../src/paper-code/ebisu/`.
  - Recall probability at elapsed time t is Beta-distributed at a reference time and propagated through exponential decay (v2). v3 adds an ensemble of half-lives approximating a power law. Updates are closed-form Bayesian, with no global optimisation. It handles binomial and fuzzy quiz results and lets you rank cards by recall probability without a schedule. A clean example of a per-card posterior instead of a point estimate.
- **Randazzo (2022).** *Memory Models for Spaced Repetition Systems*. MSc thesis, Politecnico di Milano.
  - Local: `randazzo2022-memory-models-srs-thesis.pdf`.
  - Data: Anki review logs (author's and a public sample).
  - Systematic comparison of memory models on Anki logs, including a DASH-style RNN variant (DASH[RNN]) and an SM-17/18-style model. Methodologically close to what Shuhari needs.
- **Lindsey (2014).** *Probabilistic Models of Student Learning and Forgetting*. PhD thesis, University of Colorado.
  - **Lead.** On CU Scholar, https://scholar.colorado.edu/downloads/q811kk00z; fetch blocked.
  - The full DASH and Bayesian-nonparametric treatment.
- **Mozer & Lindsey (2016).** "Predicting and improving memory retention: Psychological theory matters in the big data era." In M. Jones (ed.), *Big Data in Cognitive Science*, pp. 34–64.
  - Local: `mozer2016-psychological-theory-big-data.pdf` (supplied by the project owner 2026-11-10; author preprint dated 2016-02-11, the `MozerLindsey2017.pdf` from Mozer's page).
  - A condensed summary of DASH and the argument for theory-constrained ML.

- **Schill (2026).** "Interpretable memory models for spaced repetition." arXiv 2610.10548.
  - Local: `schill2026-interpretable-memory-models-sbd.pdf`.
  - Code: `../../src/paper-code/memory-model-benchmark-for-spaced-repetition/`.
  - Data: anki-revlogs-10k, **public**.
  - SBD is a 7-weight model with three states: stability, *brittleness* and difficulty. It uses a Gamma-frailty power-law retention curve plus a "virtual age" term. It comes within about 1% of FSRS-7 log-loss with about 80% fewer parameters.
  - It invokes the **Lucas critique**: accuracy on logs generated by an existing scheduler cannot show how a model behaves under a new policy.
  - Benchmarked against FSRS, but not by the FSRS authors. The text and Table 2 disagree on RMSE.
- **Shen, Hu, Chen, Liu, Liang & Sun (2024/2026).** "Evolvable psychology informed neural network for memory behavior modeling" (PsyINN). *Information Processing & Management* 63:104312. arXiv 2408.14492.
  - Local: `shen2024-psyinn-evolvable-psychology-nn.pdf`.
  - A neural network trained jointly with differentiable sparse regression, so the memory-equation "descriptors" evolve during training. This is the physics-informed-NN pattern applied to forgetting curves.
- **Shen, Hu, Li, Liu & Sun (2026).** "Invariant representation learning for memory behavior modeling via adaptive environment separation" (I-Mem). AAAI 2026.
  - Local: `shen2026-i-mem-invariant-memory-modeling.pdf`.
  - Contrastive and decorrelation objectives suppress environment-specific spurious features in review sequences. A possible tool against the shift from the logging scheduler to the deploying one.
- **Shen, Hu, Chen, Sun, Liu (2025).** "ROKAN: Toward interpretable and domain-robust memory behavior modeling." CIKM 2025. DOI 10.1145/3746252.3761087.
  - **Lead.** ACM open access; fetch blocked.
  - MCM-style memory traces written as a differentiable ODE, with Kolmogorov–Arnold networks to recover readable equations, plus a DRO loss for cross-domain robustness.
- **Sun, Chen, Huang, Hu, Liang & Shen (2025).** "Combining denoised neural network and genetic symbolic regression for memory behavior modeling via dynamic asynchronous optimization" (SPsyINN). KDD 2025. DOI 10.1145/3711896.3736886.
  - **Lead.** ACM open access; fetch blocked.
  - Classical memory equations act as knowledge modules that constrain a neural network, while genetic symbolic regression evolves new forgetting equations.
- **Liu, Li, Shen, Sun & Yang (2024).** "Automated discovery of symbolic laws governing skill acquisition from naturally occurring data." *Nature Computational Science*. arXiv 2404.05689.
  - Local: `liu2024-automated-discovery-symbolic-laws-skill.pdf`.
  - Code: https://github.com/ccnu-mathits/ADM (not cloned).
  - Data: Lumosity logs, not public.
  - A deep latent-state model, distilled into equations by symbolic regression. A pipeline for *discovering* forgetting laws from review logs instead of choosing them.
- **Ma, Wang, Zhu et al. (2022).** "Reconciling cognitive modeling with knowledge forgetting: A continuous time-aware neural network approach" (CT-NCM). IJCAI 2022.
  - Local: `ma2022-ct-ncm-continuous-time-forgetting.pdf`.
  - Neural-Hawkes continuous-time learning and forgetting inside a cognitive-diagnosis model.
- **Zhou, Bamler, Wu & Tejero-Cantero (2024).** "Predictive, scalable and interpretable knowledge tracing on structured domains" (PSI-KT). ICLR 2024. arXiv 2403.13179.
  - Local: `zhou2024-psi-kt-structured-domains.pdf`.
  - Code: `../../src/paper-code/psi-kt/`.
  - Data: ASSISTments 2012 and 2017, Junyi 2015, **public**.
  - A hierarchical generative model: per-learner traits, Ornstein–Uhlenbeck-style forgetting of each knowledge state, and a learned prerequisite graph coupling items, with scalable variational inference for continual personalisation. The best template found for a Bayesian, multi-item, transfer-aware memory model.
- **Other neural and KT-style forgetting models.** All **leads**; free copies not fetched:
  - Ruan, Wei & Landay (2021), "Variational deep knowledge tracing for language learning," LAK 2021, DOI 10.1145/3448139.3448170 (ACM open access; blocked). Duolingo data.
  - Zylich & Lan (2021), "Linguistic skill modeling for second language acquisition," LAK 2021, DOI 10.1145/3448139.3448153.
  - Ma, Hettiarachchi, Fukui & Ando (2023), "Each encounter counts: Modeling language learning and forgetting," LAK 2023, DOI 10.1145/3576050.3576062 (ACM open access; blocked). Extended in *ACM TKDD* 2025, DOI 10.1145/3778163.
  - Sha, Gu & Nunes (2025), "Is there a better way to forget? Modelling memory decay in deep knowledge tracing," *Knowledge-Based Systems* 114884, DOI 10.1016/j.knosys.2025.114884. Ablates decay functions inside DKT and finds them often not robust.
  - Matayoshi, Uzun & Cosyn (2019), "Deep (un)learning: Using neural networks to model retention and forgetting in an adaptive learning system," AIED 2019, DOI 10.1007/978-3-030-23204-7_22. ALEKS data.
  - Sahebi et al. (2024), "MoMENt: Marked point processes with memory-enhanced neural networks for user activity modeling," *ACM TKDD*, DOI 10.1145/3649504. Models *when* learners show up.
  - Zhao, Shao, Qiao, Yang, Liu & Zhao (2026), "Research on memory algorithm based on time series model and reinforcement learning," *Expert Systems*, DOI 10.1111/exsy.70269. GLD-HLR plus PPO interval optimisation.
  - Pokrywka, Biedalak, Graliński & Biedalak (2023), "Modeling spaced repetition with LSTMs," CSEDU 2023, DOI 10.5220/0011724000003470. SuperMemo-affiliated authors, so it may belong in `../fsrs/`.
- **Duolingo, post-HLR.** No peer-reviewed SRS paper was found.
  - Bicknell, Brust & Settles (2023), "How Duolingo's AI learns what you need to learn," *IEEE Spectrum*. Local: `web/ieee-spectrum-duolingo-birdbrain.md`.
  - Bicknell & Brust (2020), "Learning how to help you learn: Introducing Birdbrain," Duolingo blog. Local: `web/duolingo-blog-introducing-birdbrain.md`.
  - Duolingo (2023), "The Duolingo Method for app-based teaching and learning," whitepaper. Local: `duolingo2023-duolingo-method-whitepaper.pdf`.
  - Birdbrain v1 is an IRT/Elo-style logistic model with single-step SGD updates of learner ability and exercise difficulty. Birdbrain v2 is an LSTM that compresses each learner's history into a 40-dimensional ability vector, updated within minutes and including partial lessons. Shows industry moving from per-item half-lives to learner-state embeddings for exercise selection.

## 4. Content-aware, semantic and LLM-informed models

- **Shu, Balepur, Feng & Boyd-Graber (2024).** "KARL: Knowledge-Aware Retrieval and Representations aid Retention and Learning in Students." EMNLP 2024.
  - Local: `shu2024-karl.pdf`.
  - Code: `../../src/paper-code/fact-repetition/`. The repo bundles a 54 MB `data/karl-dev.gz` and a 13 MB pickle.
  - Data: 123k study logs over trivia flashcards *with card text*, **public** at https://huggingface.co/datasets/nbalepur/KARL.
  - DKT-style model plus BERT embeddings of the card. For each card, it retrieves the user's history on *semantically similar* cards. Beats FSRS and HLR on AUC and calibration, and was tested online with a delta-to-target-retention scheduler. The closest existing work to "card text plus related-card history informs recall".
- **Randazzo (2025).** "Content-aware spaced repetition." Blog essay.
  - Local: `web/randazzo-content-aware-spaced-repetition.md`.
  - Separates the memory model from the scheduler, reviews KARL, and reports small FSRS-plus-note-sibling experiments (best AUC about 0.64 on 4.4k reviews). Names the main blocker: no public dataset joins card text and review logs at scale.
- **Randazzo & Campbell (2026).** "Formalizing memory models." AnkiHub community post.
  - Local: `web/randazzo-campbell-formalizing-memory-models.md`.
  - A formal interface for memory models that covers SM-2, FSRS and content-aware models: what a model consumes (collection, card and note content, review history) and what it outputs. Directly relevant to designing Shuhari's model API so it does not foreclose content-aware models.
- **Lee, Bae, Kim et al. (2024).** "Language model can do knowledge tracing: Simple but effective method to integrate language model and knowledge tracing task." arXiv 2406.02893.
  - Local: `lee2024-language-model-can-do-kt.pdf`.
  - Data: public KT benchmarks with question text.
  - PLM encoders over question and concept text inside KT models. Gains in accuracy and cold start.
- **Jung, Yoo, Yoon & Jang (2024).** "CLST: Cold-start mitigation in knowledge tracing by aligning a generative language model as a students' knowledge tracer." arXiv 2406.10296.
  - Local: `jung2024-clst-cold-start-llm-kt.pdf`.
  - Fine-tunes an LLM on response histories rendered as natural language. Targets few-learner settings.
- **Norris, Gal & Bulathwela (2025).** "Next token knowledge tracing: Exploiting pretrained LLM representations to decode student behaviour." arXiv 2511.02599.
  - Local: `norris2025-next-token-knowledge-tracing.pdf`.
  - KT as next-token prediction over the history plus question text.
- **Lee & Park (2026).** "Can a system-one LLM perform knowledge tracing when few or no learners are logged?" arXiv 2610.11135.
  - Local: `lee2026-system-one-llm-kt-few-learners.pdf`.
  - A zero-shot LLM probability reaches mean AUC of about 0.71 over 7 datasets. That beats deep KT trained on 8 learners. A cold-start prior for brand-new decks.
- **Bhattacharyya, Mitton, Abboud & Woodhead (2026).** "Faster, cheaper, more accurate: Specialised knowledge tracing models outperform LLMs." arXiv 2603.02830.
  - Local: `bhattacharyya2026-specialised-kt-beats-llms.pdf`.
  - Data: Eedi.
  - Counterpoint: small KT models beat LLMs on accuracy, cost and latency once data exists. Argues that LLMs belong in priors and features, not in the per-review inference path.

- **Srivastava & Goodman (2021).** "Question generation for adaptive education" (LM-KT). ACL 2021. arXiv 2106.04262.
  - Local: `srivastava2021-question-generation-adaptive-lmkt.pdf`.
  - Code: https://github.com/meghabyte/acl2021-education (not cloned).
  - Data: Duolingo SLAM, **public**.
  - A pretrained LM fine-tuned on item text plus history to predict correctness on *unseen* items. A content-aware cold-start recall model, used as a KARL baseline.
- **Lee, Yoon, Yun, Park, Jung, Stratton & Kim (2024).** "Difficulty-focused contrastive learning for knowledge tracing with a large language model-based difficulty prediction." LREC-COLING 2024. arXiv 2312.11890.
  - Local: `lee2024-llm-difficulty-contrastive-kt.pdf`.
  - LLM-predicted difficulty for unseen items, used as a cold-start prior.
- **Scarlatos, Fernandez, Ormerod, Lottridge & Lan (2025).** "SMART: Simulated students aligned with item response theory for question difficulty prediction." EMNLP 2025. arXiv 2507.05129.
  - Local: `scarlatos2025-smart-simulated-students-irt.pdf`.
  - DPO-aligns LLM "students" to IRT abilities, then estimates difficulty of new items from simulated responses.
- **Gooding & Tragut (2022).** "One size does not fit all: The case for personalised word complexity models." Findings of NAACL 2022. arXiv 2205.02564.
  - Local: `gooding2022-personalised-word-complexity.pdf`.
  - Per-reader word-difficulty models via active learning beat a global model. A cheap per-user difficulty prior for vocabulary.
- **Zhao (2025).** "LECTOR: LLM-enhanced concept-based test-oriented repetition for adaptive spaced learning." arXiv 2508.03275.
  - Local: `zhao2025-lector-llm-concept-repetition.pdf`.
  - Simulation only, with 100 synthetic learners. Weak evidence, but the most direct attempt to put an **LLM-judged semantic-confusion/interference term** inside an SRS scheduler.
- **Liu, Zhang, Zhou, Shen & Sun (2025).** "Mitigating orthographic interference: Exploring the combined effects of L2 interlexical similarities on vocabulary memory with big data." *Journal of Memory and Language* 104707. DOI 10.1016/j.jml.2025.104707.
  - **Lead only.** The project owner looked for a copy on 2026-11-10 and found none available.
  - Large-scale log analysis of how orthographic similarity between items affects memory. Item-interference features.

## 5. Scheduling as an optimisation problem

- **Novikoff, Kleinberg & Strogatz (2012).** "Education of a model student." *PNAS* 109(6):1868–1873. DOI 10.1073/pnas.1109863109.
  - Local: `novikoff2012-education-model-student.pdf` (PDF from Strogatz's site; includes the SI).
  - An abstract combinatorial model in which items need reviews at spacings dictated by sequences {a_k}, {b_k}. Gives optimal and asymptotic rates for introducing new material under a one-item-per-step constraint. A theory of the new-versus-review trade-off.
- **Reddy, Labutov, Banerjee & Joachims (2016).** "Unbounded human learning: Optimal scheduling for spaced repetition." KDD 2016. arXiv 1602.07032.
  - Local: `reddy2016-unbounded-human-learning.pdf`.
  - Code: `../../src/paper-code/leitnerq/`, which contains Jupyter and Julia notebooks.
  - Data: a Mechanical Turk Japanese-vocabulary experiment and Mnemosyne logs, distributed via http://siddharth.io/leitnerq. Public status unverified.
  - Models a Leitner system as a **queueing network** with exponential forgetting. Derives the *maximum sustainable rate of new-item introduction* and the review-rate allocation across decks that maximises it. Clean theory for the "how many new cards per day" knob.
- **Tabibian, Upadhyay, De, Zarezade, Schölkopf & Gomez-Rodriguez (2019).** "Enhancing human learning via spaced repetition optimization" (MEMORIZE). *PNAS* 116(10):3988–3993. arXiv 1712.01856 (titled "Optimizing Human Learning").
  - Local: `tabibian2019-memorize.pdf`.
  - Code: `../../src/paper-code/memorize/`.
  - Data: Duolingo HLR, public.
  - Reviews are a marked temporal point process. Optimal stochastic control with a quadratic cost on review intensity gives a closed form: **review intensity ∝ (1 − recall probability)**. The evaluation is a quasi-experimental natural experiment on observational logs.
- **Upadhyay, De & Gomez-Rodriguez (2018).** "Deep reinforcement learning of marked temporal point processes." NeurIPS 2018. arXiv 1805.09360.
  - Local: `upadhyay2018-deep-rl-marked-tpp.pdf`.
  - Code: https://github.com/Networks-Learning/tpprl (not cloned).
  - Policy-gradient RL over continuous-time event intensities, with spaced repetition as one application on Duolingo data. Learns *when* to review, without a discrete daily step.
- **Reddy, Levine & Dragan (2017).** "Accelerating human learning with deep reinforcement learning." NIPS 2017 Workshop on Teaching Machines, Robots, and Humans.
  - Local: `reddy2017-deep-rl-tutor.pdf`.
  - Code: `../../src/paper-code/deeptutor/`.
  - Model-free RL (TRPO) trained against simulated students (EFC, HLR and GPL memory models) as a POMDP. It is competitive with heuristics only under some models. An early warning that RL schedulers inherit their simulator's assumptions.
- **Hunziker, Chen, Mac Aodha, Gomez-Rodriguez, Krause, Perona, Yue & Singla (2019).** "Teaching multiple concepts to a forgetful learner." NeurIPS 2019. arXiv 1805.08322.
  - Local: `hunziker2019-teaching-forgetful-learner.pdf`.
  - Data: user studies in German-vocabulary and biodiversity apps.
  - Greedy scheduling of *which* item to show next, with near-optimality guarantees from submodularity, for HLR-type memory models with many items. Gives a regime where greedy is provably near-optimal.
- **Nioche, Murena, de la Torre-Ortiz & Oulasvirta (2021).** "Improving artificial teachers by considering how people learn and forget." IUI 2021. arXiv 2102.04174.
  - Local: `nioche2021-artificial-teachers-learn-forget.pdf`.
  - Code: `../../src/paper-code/ActiveTeachingModel/`, which bundles a 30 MB simulation archive.
  - Model-based teacher: online Bayesian inference of the learner's exponential-decay parameters, plus a **planning** horizon over a session, versus Leitner and myopic baselines. User study.
- **Bruckner & Nioche (2020).** "[Re] Faster teaching via POMDP planning." *ReScience C* 6(1). DOI 10.5281/zenodo.4242943.
  - Local: `bruckner2020-re-faster-teaching-pomdp.pdf`.
  - Replicates Rafferty et al. **Lead:** Rafferty, Brunskill, Griffiths & Shafto (2016), "Faster teaching via POMDP planning," *Cognitive Science* 40(6):1290–1332, DOI 10.1111/cogs.12290.
  - Teaching as POMDP planning over a learner model.
- **Khajah, Lindsey & Mozer (2014).** "Maximizing students' retention via spaced review: Practical guidance from computational models of memory." *Topics in Cognitive Science* 6(1):157–169. DOI 10.1111/tops.12077.
  - Local: `khajah2014-maximizing-retention-spaced-review.pdf` (supplied by the project owner 2026-11-10; published version).
  - Simulates optimal review under ACT-R and MCM with a time budget. Finds simple heuristics that get near-optimal: review items when their predicted recall falls to a threshold. Relevant to "is threshold scheduling good enough".
- **Yang, Shen, Liu, Yang, Zhang & Yu (2020).** "TADS: Learning time-aware scheduling policy with Dyna-style planning for spaced repetition." SIGIR 2020. DOI 10.1145/3397271.3401316.
  - **Lead.** ACM DL fetch blocked.
  - Model-based RL (Dyna) with a time-interval-aware recall predictor.
- **Xiao & Wang (2024).** "DRL-SRS: A deep reinforcement learning approach for optimizing spaced repetition scheduling." *Applied Sciences* 14(13):5591.
  - Local: `xiao2024-drl-srs.pdf` (PolyU repository copy).
  - Data: Duolingo HLR, public.
  - A Transformer recall model serves as the simulator, and DQN chooses review *intervals*, not the next item. Representative of the recent "learned simulator + RL" pattern. Treat its claims with the Reddy (2017) caveat.
- **Clement, Roy, Oudeyer & Lopes (2015).** "Multi-armed bandits for intelligent tutoring systems." *JEDM* 7(2). arXiv 1310.3174.
  - Local: `clement2015-bandits-its.pdf`.
  - Code: https://github.com/flowersteam/kidlearn_lib (not cloned).
  - Bandits choose activities by recent *learning progress* rather than estimated mastery (ZPDES). An alternative to model-heavy scheduling, relevant to the megaproject.
- **Whitehill & Movellan (2018).** "Approximately optimal teaching of approximately optimal learners." *IEEE Transactions on Learning Technologies* 11(2):152–164.
  - **Lead only.**
  - A control-theoretic teacher for a learner that is itself modelled as approximately rational.
- **Doroudi, Aleven & Brunskill (2019).** "Where's the reward? A review of reinforcement learning for instructional sequencing." *IJAIED* 29(4):568–620. DOI 10.1007/s40593-019-00187-x.
  - **Lead only.**
  - About half of empirically tested RL sequencing policies beat baselines. Those grounded in cognitive theory (e.g. spacing models) do best. The key sanity check for RL schedulers.

- **Upadhyay, Lancashire, Moser & Gomez-Rodriguez (2020).** "Large-scale randomized experiment reveals machine learning helps people learn and remember more effectively." arXiv 2010.04430. Published as *npj Science of Learning* 6:26 (2021).
  - Local: `upadhyay2020-randomized-experiment-ml-learning.pdf`.
  - Code: `../../src/paper-code/spaced-selection/`. It includes `data/spaced-algorithms/stats_20200101.csv`, a 13 MB aggregate stats file; the per-review schema is in `data/README.md`.
  - Data: the Swift driving-theory app.
  - A rare **RCT** of an ML item-selection policy against heuristics with thousands of learners. It found about 67% better retention and higher return rates. A template for online evaluation.
- **Zhang & Frazier (2021).** "Restless bandits with many arms: Beating the central limit theorem." arXiv 2107.11911.
  - Local: `zhang2021-restless-bandits-many-arms.pdf`.
  - Not SRS-specific: no SRS restless-bandit or Whittle-index paper was found. Finite-horizon restless bandits with many arms and a fixed fraction pulled per period, with LP-based index policies and optimality-gap bounds. This maps onto "N cards, K reviews per day".
- **Yancey & Settles (2020).** "A sleeping, recovering bandit algorithm for optimizing recurring notifications." KDD 2020. DOI 10.1145/3394486.3403351.
  - Local: `yancey2020-sleeping-recovering-bandit-notifications.pdf` (supplied by the project owner 2026-11-10; published version).
  - Duolingo's Recovering Difference Softmax chooses *which* reminder template to send each day: a sleeping bandit (per-user template eligibility) with a recovery term (a template works less well the more recently the user saw it, then recovers). It optimises notification content, not send time, so it is reusable for varying reminder wording rather than for "when to nudge the user to review". Reported gains: +0.5% daily active users and +2% new-user retention.
- **Kubotani, Fukuhara & Morishima (2021).** "RLTutor: Reinforcement learning based adaptive tutoring system by modeling virtual student with fewer interactions." IJCAI 2021 AI4EDU workshop. arXiv 2108.00268.
  - Local: `kubotani2021-rltutor.pdf`.
  - Code: https://github.com/YoshikiKubotani/rltutor (not cloned).
  - Fits a virtual student from a few real interactions, then trains the policy on it.
- **Wang (2026).** "Optimal daily allocation between vocabulary and grammar in second-language study: a normative control model." Research Square preprint.
  - Local: `wang2026-optimal-daily-allocation-vocab-grammar.pdf`.
  - Finite-horizon optimal control of a daily time budget, with Zipfian text coverage and exponential forgetting. Informs "when to stop adding new cards".
- **Further scheduling leads** (no copies fetched):
  - Cao, Yan, Sana & Carvalho (2025), "Balancing spacing and repetition for time-constrained learning," OSF preprint, https://doi.org/10.31219/osf.io/f6xu2_v3 (free; fetch blocked). Under a fixed time budget, more repetitions at shorter spacing beat fewer widely spaced ones, especially for hard items. N=1,944. Human ground truth for budget-constrained schedulers; possibly also in `../cognitive/`.
  - Guerra, Meneses, Muñoz & Rodas-Coloma (2026), "Learning as a controlled dynamical system: EKF–ODE identification and effort-constrained practice scheduling from LMS logs," *Big Data and Cognitive Computing*, https://doi.org/10.3390/bdcc10100352 (MDPI open access; blocked). EKF system identification plus optimal control. Data: OULAD, public.
  - Zhang, Brun & Boyer (2022), "Managing learners' memory strength in a POMDP-based learning path recommender system," AIED 2022, DOI 10.1007/978-3-031-11647-6_53.
  - Sinha (2019), "Using deep reinforcement learning for personalizing review sessions on e-learning platforms with spaced repetition," MSc thesis, KTH, http://urn.kb.se/resolve?urn=urn:nbn:se:kth:diva-253789.
  - Zhao, Wang & Zhang (2025), "Faster words memorization: Reaction time-aware interval repeat memory optimization," PRICAI 2025, DOI 10.1007/978-981-95-7072-0_47.

**LLM-simulated learners** (for offline scheduler evaluation)
- **Wang, Tomlin, Hu, Dillon & Linzen (2026).** "Simulating human memory with language models." arXiv 2605.25680.
  - Local: `wang2026-simulating-human-memory-lms.pdf`.
  - Code: `../../src/paper-code/simulating-memory/`. Its 798 MB `runs/` directory of experiment outputs was deleted after cloning; it is available upstream.
  - LLM user-simulators remember far better than humans even when told to imitate them. Prompting plus a "compactor" make their forgetting more human-like. Necessary reading before using LLM learners to evaluate a scheduler.
- **Yuan et al. (2026).** "Towards valid student simulation with large language models." arXiv 2601.05473.
  - Local: `yuan2026-valid-student-simulation-llm.pdf`.
  - The "competence paradox", and an explicit Epistemic State Specification for simulated students.
- **Song, Guo & Lin (2026).** "Simulating novice students using machine unlearning and relearning in large language models." arXiv 2603.26142.
  - Local: `song2026-novice-students-unlearning.pdf`.
- **Liu, Yin, Tan et al. (2025).** "The imperfect learner: Incorporating developmental trajectories in memory-based student simulation." arXiv 2511.05903.
  - Local: `liu2025-imperfect-learner-student-simulation.pdf`.

## 6. Knowledge tracing and learner modelling (time, forgetting, related items)

KT predicts correctness on a stream of items tagged with skills. It is relevant for related cards, shared-concept transfer, and the megaproject. Most public KT benchmarks (ASSISTments, KDD Cup 2010 Algebra/Bridge, Statics, EdNet, slepemapy.cz) are public. See `corpus/data/`.

**Classics**
- **Corbett & Anderson (1994).** "Knowledge tracing: Modeling the acquisition of procedural knowledge." *UMUAI* 4:253–278. DOI 10.1007/BF01099821.
  - **Lead only.**
  - BKT: a 2-state HMM per skill (learn, guess and slip probabilities) with no forgetting.
- **Pavlik, Cen & Koedinger (2009).** "Performance factors analysis – A new alternative to knowledge tracing." AIED 2009.
  - Local: `pavlik2009-performance-factors-analysis.pdf` (ERIC).
  - Logistic regression on per-skill success and failure counts. The standard simple logistic learner model.
- **Pavlik, Eglington & Harrell-Williams (2021).** "Logistic knowledge tracing: A constrained framework for learner modeling." *IEEE TLT*. arXiv 2005.00869.
  - Local: `pavlik2020-logistic-knowledge-tracing.pdf`.
  - Code: `../../src/paper-code/LKT/` (R package).
  - A grammar of features (counts, recency, power-law decay, PPE, spacing, logit-transformed propensities) composed into a logistic model, with feature search. A template for a transparent, regularised, extensible memory model.
- **Pelánek (2017).** "Bayesian knowledge tracing, logistic models, and beyond: an overview of learner modeling techniques." *UMUAI* 27.
  - Local: `pelanek2017-learner-modeling-overview.pdf`.
  - Best single taxonomy of BKT, logistic and Elo models and their forgetting extensions.

**Elo-family online estimation (adaptive fact practice)**
- **Pelánek (2016).** "Applications of the Elo rating system in adaptive educational systems." *Computers & Education* 98.
  - Local: `pelanek2016-elo-adaptive-educational-systems.pdf`.
- **Pelánek, Papoušek, Řihák, Stanislav & Nižnan (2017).** "Elo-based learner modeling for the adaptive practice of facts." *UMUAI* 27(1):89–118.
  - Local: `pelanek2017-elo-adaptive-practice-of-facts.pdf`.
  - Data: slepemapy.cz geography practice, **public** (https://www.fi.muni.cz/adaptivelearning/?a=data).
  - Prior knowledge comes from Elo over learner ability and item difficulty. Current knowledge comes from PFA-Elo with decay. Elo-style O(1) online updates fit an offline-first app.
- **Pelánek (2014).** "Application of time decay functions and the Elo system in student modeling." EDM 2014.
  - Local: `pelanek2014-time-decay-elo.pdf`.
  - Forgetting added to Elo and PFA via time-decay functions of response history.
- **Klinkenberg, Straatemeier & van der Maas (2011).** "Computer adaptive practice of maths ability using a new item response model for on the fly ability and difficulty estimation." *Computers & Education* 57(2):1813–1824. DOI 10.1016/j.compedu.2011.02.003.
  - Local: `klinkenberg2011-math-garden-elo-adaptive-practice.pdf` (supplied by the project owner 2026-11-10; published version).
  - Math Garden: Elo with a speed–accuracy scoring rule (the high-speed-high-stakes rule) that uses RT and a deadline. On-the-fly item calibration.
- **Vermeiren, Kruis, Bolsinova, van der Maas & Hofman (2025).** "Psychometrics of an Elo-based large-scale online learning system." *Computers & Education: AI* 8:100376. DOI 10.1016/j.caeai.2025.100376.
  - **Lead.** Open access; fetch blocked.

**Deep KT, with and without time**
- **Piech et al. (2015).** "Deep knowledge tracing." NeurIPS 2015. arXiv 1506.05908.
  - Local: `piech2015-deep-knowledge-tracing.pdf`.
  - Code: https://github.com/chrispiech/DeepKnowledgeTracing (not cloned).
- **Khajah, Lindsey & Mozer (2016).** "How deep is knowledge tracing?" EDM 2016. arXiv 1604.02416.
  - Local: `khajah2016-how-deep-is-kt.pdf`.
  - Code: https://github.com/mmkhajah/dkt (not cloned).
  - BKT plus forgetting, individual abilities and skill discovery matches DKT. Explicit forgetting and individual differences account for most of DKT's gains.
- **Zhang, Shi, King & Yeung (2017).** "Dynamic key-value memory networks for knowledge tracing" (DKVMN). WWW 2017. arXiv 1611.08108.
  - Local: `zhang2017-dkvmn.pdf`.
- **Pandey & Karypis (2019).** "A self-attentive model for knowledge tracing" (SAKT). EDM 2019. arXiv 1907.06837.
  - Local: `pandey2019-sakt.pdf`.
- **Choi et al. (2020).** "Towards an appropriate query, key, and value computation for knowledge tracing" (SAINT). L@S 2020. arXiv 2002.07033.
  - Local: `choi2020-saint.pdf`.
  - Data: EdNet, **public** (https://github.com/riiid/ednet).
- **Shin et al. (2021).** "SAINT+: Integrating temporal features for EdNet correctness prediction." LAK 2021. arXiv 2010.12042.
  - Local: `shin2021-saint-plus.pdf`.
  - Elapsed-time and lag-time embeddings in a Transformer.
- **Ghosh, Heffernan & Lan (2020).** "Context-aware attentive knowledge tracing" (AKT). KDD 2020. arXiv 2007.12324.
  - Local: `ghosh2020-akt-context-aware-attentive-kt.pdf`.
  - Code: https://github.com/arghosh/AKT (not cloned).
  - Monotonic attention with exponential decay over distance (forgetting inside attention), plus Rasch item embeddings.
- **Im, Choi, Kook & Lee (2023).** "Forgetting-aware linear bias for attentive knowledge tracing" (FoLiBi). CIKM 2023. arXiv 2309.14796.
  - Local: `im2023-folibi-forgetting-aware-linear-bias.pdf`.
  - ALiBi-style recency bias, because attention KT stops modelling forgetting on long histories.
- **Nagatani et al. (2019).** "Augmenting knowledge tracing by considering forgetting behavior" (DKT-Forget). WWW 2019. DOI 10.1145/3308558.3313565.
  - **Lead.** CC-BY on ACM DL; fetch blocked. Reimplemented in pyKT and HawkesKT.
  - DKT plus repeated-time-gap, sequence-time-gap and past-trial-count inputs.
- **Shen et al. (2022).** "Monitoring student progress for learning process-consistent knowledge tracing." *IEEE TKDE*, extended version of LPKT (KDD 2021, DOI 10.1145/3447548.3467237).
  - Local: `shen2022-lpkt-monitoring-student-progress.pdf`.
  - Learning-gain and forgetting gates driven by answer time and interval time.
- **Wang, Ma, Zhang et al. (2021).** "Temporal cross-effects in knowledge tracing" (HawkesKT). WSDM 2021. DOI 10.1145/3437963.3441802.
  - **Lead only** (paper).
  - Code: `../../src/paper-code/HawkesKT/`.
  - A Hawkes process in which each past interaction with skill j excites or inhibits skill i, with a learned per-pair temporal kernel. The cleanest model of **"reviewing A changes recall of related B over time"**.
- **Pandey & Srivastava (2020).** "RKT: Relation-aware self-attention for knowledge tracing." CIKM 2020. arXiv 2008.12736.
  - Local: `pandey2020-rkt-relation-aware-kt.pdf`.
  - Code: https://github.com/shalini1194/RKT (not cloned).
  - Attention weighted by exercise relations (from text similarity and performance) and by exponential forgetting.
- **Choffin, Popineau, Bourda & Vie (2019).** "DAS3H: Modeling student learning and forgetting for optimally scheduling distributed practice of skills." EDM 2019. arXiv 1905.06873.
  - Local: `choffin2019-das3h.pdf`.
  - Code: `../../src/paper-code/das3h/`.
  - Data: ASSISTments 2012, KDD Cup Algebra 2005 and Bridge 2006, all **public**.
  - Extends DASH to multi-skill items: time-windowed success and attempt counts per skill in a logistic (or factorisation-machine) model. The explicit bridge between KT and spaced-repetition scheduling.
- **Liu et al. (2023).** "simpleKT: A simple but tough-to-beat baseline for knowledge tracing." ICLR 2023. arXiv 2302.06881.
  - Local: `liu2023-simplekt.pdf`.
- **Liu et al. (2022).** "pyKT: A Python library to benchmark deep learning based knowledge tracing models." NeurIPS 2022 Datasets & Benchmarks. arXiv 2206.11460.
  - Local: `liu2022-pykt-benchmark.pdf`.
  - Code: https://github.com/pykt-team/pykt-toolkit (not cloned; large). It implements most models in this section.
  - Many reported KT gains vanish under a consistent protocol.
- **Liu et al. (2023).** "XES3G5M: A knowledge tracing benchmark dataset with auxiliary information." NeurIPS 2023 Datasets & Benchmarks.
  - Local: `liu2023-xes3g5m-kt-dataset.pdf`.
  - Dataset: https://github.com/ai4ed/XES3G5M (licensed download). 5.5M interactions with question text and a concept tree, so a benchmark for text-aware models.
- **Pelánek (2019).** "Measuring similarity of educational items: an overview." *IEEE TLT*.
  - Local: `pelanek2019-measuring-item-similarity.pdf`.
  - Item–item similarity from content versus performance data. A building block for sibling and related-card handling.

## 7. Evaluation methodology for memory models

- **Pelánek (2015).** "Metrics for evaluation of student models." *JEDM* 7(2):1–19.
  - Local: `pelanek2015-metrics-evaluation-student-models.pdf`.
  - Use log-likelihood or RMSE, not MAE. AUC ignores calibration, which is what a threshold scheduler actually consumes. Shows how metric choice changes which model looks better.
- **Pelánek (2018).** "The details matter: methodological nuances in the evaluation of student models." *UMUAI* 28(3):207–235.
  - Local: `pelanek2018-details-matter-evaluation.pdf`.
  - Train/test splitting (by learner, time or item), global versus per-learner averaging, and data filtering each change conclusions.
- **Pelánek, Řihák & Papoušek (2016).** "Impact of data collection on interpretation and evaluation of student models." LAK 2016.
  - Local: `pelanek2016-impact-data-collection-evaluation.pdf`.
  - **Selection and attrition bias.** The adaptive policy that generated the logs (and learner dropout) shapes them, which biases learning curves and model comparisons. This applies directly to evaluating a model on logs produced by FSRS or by Shuhari's own scheduler.
- **Effenberger & Pelánek (2020).** "Impact of methodological choices on the evaluation of student models." AIED 2020.
  - Local: `effenberger2020-methodological-choices-evaluation.pdf`.
  - Empirical: metric, filtering and cross-validation choices reorder model rankings.
- **Pelánek & Řihák (2018).** "Analysis and design of mastery learning criteria." *New Review of Hypermedia and Multimedia*.
  - Local: `pelanek2018-mastery-learning-criteria.pdf`.
  - The decision rule on top of a model matters as much as the model's accuracy. Analogous to choosing a target retention or "graduated" rule.
- **Gervet, Koedinger, Schneider & Mitchell (2020).** "When is deep learning the best approach to knowledge tracing?" *JEDM* 12(3):31–54.
  - Local: `gervet2020-when-is-deep-learning-best-kt.pdf`.
  - Code: `../../src/paper-code/learner-performance-prediction/`. The bundled 360 MB `data/` directory (ASSISTments, Algebra, Bridge, Spanish, Statics) was deleted after cloning, so that checkout shows deletions in `git status`.
  - Feature-rich logistic regression wins on small and medium data. DKT wins at large scale and where fine timing matters. Includes calibration. The model choice depends on data scale, which matters for per-user versus pooled fitting.
- **Mandel, Liu, Levine, Brunskill & Popović (2014).** "Offline policy evaluation across representations with applications to educational games." AAMAS 2014.
  - Local: `mandel2014-offline-policy-evaluation-edu-games.pdf`.
  - Importance-sampling off-policy evaluation of teaching policies from logs.
- **Doroudi, Thomas & Brunskill (2017).** "Importance sampling for fair policy selection." UAI 2017.
  - Local: `doroudi2017-importance-sampling-fair-policy-selection.pdf` (PMLR asset copy).
  - IS-based policy selection can systematically prefer the worse policy. A caveat for offline scheduler comparison.
- **Zhan, Chen, Chen, Pan & Cai (2026).** "Temporal smoothness doubly robust learning for debiased knowledge tracing." IJCAI 2026. arXiv 2605.05958.
  - Local: `zhan2026-doubly-robust-debiased-kt.pdf`.
  - KT logs treated as missing-not-at-random. Propensity plus imputation (doubly robust) training, in the recommender-debiasing tradition. Applicable to "which reviews get logged depends on the scheduler".
- **Badran & Preisach (2025).** "Enhancing knowledge tracing through leakage-free and recency-aware embeddings." arXiv 2508.17092.
  - Local: `badran2025-leakage-free-recency-kt.pdf`.
  - Label leakage when multi-concept items are expanded. A common evaluation bug.
- MEMORIZE (§5) also contributes a quasi-experimental evaluation of schedules from observational logs.
- The FSRS srs-benchmark (log-loss, RMSE(bins), AUC on the anki-revlogs-10k dataset) is covered in `../fsrs/`.

- **Liu, Kamarudin & Sulaiman (2026).** "Estimating time-related decline from mathematics platform logs: rapid repetition, learner variation, and model-implied review intervals." *Frontiers in Psychology*. DOI 10.3389/fpsyg.2026.1908596.
  - Local: `liu2026-time-related-decline-math-logs.pdf`.
  - Data: Junyi, **public**.
  - Rapid within-session repetitions bias decay estimates and the review intervals derived from them. Argues for handling sub-hour revisits separately, which is relevant to same-day learning steps in Anki logs.
- **Kannan & Ravi (2026).** "Evaluation of memory decay models in spaced repetition data." EdArXiv preprint, https://doi.org/10.35542/osf.io/5hqc9_v1.
  - Local: `kannan2026-memory-decay-models-srs-data.pdf` (supplied by the project owner 2026-11-10; authors' manuscript PDF dated 2026-08-31, no preprint-server stamp; arrived as `Memory_Project (2).pdf`).
  - Data: Anki and Duolingo logs, public.
  - Adaptive schedulers make the interval depend on memory state, which confounds comparisons of curve shapes (exponential, power, stretched exponential). Stratifies by assigned interval.
- **Jeong (2026).** "Who forgets faster? Reliable individual differences in vocabulary half-life from 13 million spaced-repetition traces." OSF preprint, https://osf.io/368jq.
  - **Lead.** Per the project owner (2026-11-10), the OSF page is a preregistration with no article yet, so there are no results to cite.
  - Data: Duolingo HLR, public.
  - A preregistered reliability study of per-user half-lives with crossed user × lexeme random effects. Asks how much per-user personalisation the data actually supports.
- **Wang (2026).** "Shortcut-aware evaluation and 3C-coupled modeling for long-horizon vocabulary retention." ICAIE 2026. DOI 10.1109/icaie70080.2026.11751090.
  - **Lead.**
  - Target-adjacent "shortcut" features inflate short-horizon recall metrics. Proposes a leakage-clean protocol.
- **Schill (2026)** (§3): the Lucas-critique argument against judging models only on logs from incumbent schedulers.

## 8. ML-assisted item authoring (light coverage)

- **Heilman & Smith (2010).** "Good question! Statistical ranking for question generation." NAACL 2010.
  - Local: `heilman2010-question-generation-ranking.pdf`.
  - Overgenerate-and-rank, the ancestor of LLM-generate-then-filter.
- **Agarwal & Mannem (2011).** "Automatic gap-fill question generation from text books." BEA 2011.
  - Local: `agarwal2011-gap-fill-question-generation.pdf`.
  - Classic cloze pipeline: choose the sentence, the gap and the distractors.
- **Du, Shao & Cardie (2017).** "Learning to ask: Neural question generation for reading comprehension." ACL 2017.
  - Local: `du2017-neural-question-generation.pdf`.
  - Code: https://github.com/xinyadu/nqg (not cloned).
  - Data: SQuAD, public.
- **Felice, Taslimipoor & Buttery (2022).** "Constructing open cloze tests using generation and discrimination capabilities of transformers." Findings of ACL 2022.
  - Local: `felice2022-open-cloze-transformers.pdf`.
- **Balepur, Shu, Hoyle, … & Boyd-Graber (2024).** "A SMART mnemonic sounds like 'Glue Tonic': Mixing LLMs with student feedback to make mnemonic learning stick." EMNLP 2024. arXiv 2406.15352.
  - Local: `balepur2024-smart-mnemonics-llm.pdf`.
  - Aligns an LLM mnemonic generator on observed learning outcomes inside a flashcard app. Stated preferences diverge from what actually helps recall. The same group wrote KARL.
- **Kirkby & Matuschak (2026).** "Memory Machines: Can LLMs create lasting flashcards from readers' highlights?" Report.
  - Local: `web/kirkby-matuschak-memory-machines-report.md`.
  - Code: `../../src/paper-code/memory-machines/`.
  - Data: about 1.5k graded prompts, **public** at https://huggingface.co/datasets/laddermedia/srs-prompts.
  - LLMs identify what a highlight is about but cannot predict whether a prompt will hold up over months; the best judge is about 70% accurate. Readers agree on what to remember only about 39% of the time.
- **Kaczmarek et al. (2025).** "Optimizing retrieval-augmented generation of medical content for spaced repetition learning." arXiv 2503.01859.
  - Local: `kaczmarek2025-rag-medical-srs.pdf`.
  - Minor: a RAG pipeline for explanations on exam cards.
- **Kurdi, Leo, Parsia, Sattler & Al-Emari (2020).** "A systematic review of automatic question generation for educational purposes." *IJAIED* 30:121–204. DOI 10.1007/s40593-019-00186-y.
  - **Lead only.**
- Matuschak's notes on LLM-generated prompts:
  - Local: `web/matuschak-note-llm-prompt-generation-patterns.md` and `web/matuschak-note-llm-prompt-writing-principles.md`.
  - Not saved: https://notes.andymatuschak.org/zAetJawFYvTkJHubeyCbevq, on a dataset of expert prompts.

- **Cui & Sachan (2023).** "Adaptive and personalized exercise generation for online language learning." ACL 2023. arXiv 2306.02457.
  - Local: `cui2023-adaptive-personalized-exercise-generation.pdf`.
  - Code: https://github.com/nlpcui/AdaptiveQG (not cloned).
  - Data: Duolingo SLAM, public.
  - The KT state conditions controlled exercise generation, closing the loop between learner model and item generation.

## 9. Essays and technical write-ups (`web/`)

- **Gwern, "Spaced Repetition for Efficient Learning."** https://gwern.net/spaced-repetition
  - Local: `web/gwern-spaced-repetition.md`.
  - A broad literature review up to about 2013, with notes on software and usage patterns. Footnote-heavy, and a good citation index.
- **Michael Nielsen (2018), "Augmenting Long-term Memory."** https://augmentingcognition.com/ltm.html
  - Local: `web/nielsen-augmenting-long-term-memory.md`.
  - Practitioner analysis of Anki use for research-level material. Includes an estimate of the review cost per card over a lifetime.
- **Michael Nielsen, "Using spaced repetition systems to see through a piece of mathematics."** https://cognitivemedium.com/srs-mathematics
  - Local: `web/nielsen-srs-mathematics.md`.
- **Matuschak & Nielsen (2019), "How can we develop transformative tools for thought?"** https://numinous.productions/ttft/
  - Local: `web/matuschak-nielsen-tools-for-thought.md`.
  - The mnemonic-medium design (Quantum Country) and early retention data. The authors call it preliminary.
- **Andy Matuschak (2020), "How to write good prompts."** https://andymatuschak.org/prompts/
  - Local: `web/matuschak-how-to-write-good-prompts.md`.
- **Matuschak, notes on the mnemonic medium and Quantum Country retention:**
  - Local: `web/matuschak-note-mnemonic-medium.md` and `web/matuschak-note-quantum-country-retention.md`.
  - Link only: https://notes.andymatuschak.org/zuCfBJSkm5BnqC1qw1bLH2, on the causal impact of review sessions; the page fetched as a stub.
  - Link only: the 2022-02-28 Patreon letter "Exponentials and forgetting in Quantum Country," https://notes.andymatuschak.org/z93QR51f6HAUPLVDxE6KT1T. It is technically rich, on forgetting-curve shape in the QC data, but the page marks itself "Private copy; not to be shared publicly", so it was not saved.
- Orbit (Matuschak's mnemonic-medium platform): https://withorbit.com/; code https://github.com/andymatuschak/orbit. Not cloned; it is an app, not paper code.

- **Duolingo Birdbrain** write-ups: `web/ieee-spectrum-duolingo-birdbrain.md` and `web/duolingo-blog-introducing-birdbrain.md` (see §3).
- **Ebisu documentation:** https://fasiha.github.io/ebisu/. The same text is the README in `../../src/paper-code/ebisu/`.

## Companion code (`corpus/src/paper-code/`)

All are shallow clones. None have been built or run.

| Dir | Upstream | Paper | Notes |
|---|---|---|---|
| `halflife-regression/` | github.com/duolingo/halflife-regression | Settles & Meeder 2016 | Code only. Data is on Dataverse. |
| `ebisu/` | github.com/fasiha/ebisu | Ebisu | The README is the technical doc. |
| `memorize/` | github.com/Networks-Learning/memorize | Tabibian 2019 | |
| `leitnerq/` | github.com/rddy/leitnerq | Reddy 2016 | Python and Julia notebooks. |
| `deeptutor/` | github.com/rddy/deeptutor | Reddy 2017 | |
| `das3h/` | github.com/BenoitChoffin/das3h | Choffin 2019 | |
| `fact-repetition/` | github.com/Pinafore/fact-repetition | KARL (Shu 2024) | Bundles `data/karl-dev.gz` (54 MB) and a pickle. |
| `ActiveTeachingModel/` | github.com/AurelienNioche/ActiveTeachingModel | Nioche 2021 | Bundles a 30 MB simulation archive. |
| `LKT/` | github.com/Optimal-Learning-Lab/LKT | Pavlik 2021 | R package. |
| `HawkesKT/` | github.com/THUwangcy/HawkesKT | Wang 2021 | Also has DKT-Forget and other baselines. |
| `learner-performance-prediction/` | github.com/theophilegervet/learner-performance-prediction | Gervet 2020 | The 360 MB bundled `data/` was deleted after cloning. |
| `memory-machines/` | github.com/laddermedia/memory-machines | Kirkby & Matuschak 2026 | |
| `memory-model-benchmark-for-spaced-repetition/` | github.com/andersschill/memory-model-benchmark-for-spaced-repetition | Schill 2026 | SBD model and benchmark on anki-revlogs-10k. |
| `psi-kt/` | github.com/mlcolab/psi-kt | Zhou 2024 | |
| `spaced-selection/` | github.com/Networks-Learning/spaced-selection | Upadhyay 2020 RCT | Includes a 13 MB stats CSV. |
| `simulating-memory/` | github.com/nickatomlin/simulating-memory | Wang 2026 | The 798 MB `runs/` was deleted after cloning. `data/` (task materials) is kept. |

Notable repos *not* cloned:
- pyKT (github.com/pykt-team/pykt-toolkit): large; implements most KT models.
- tpprl (Upadhyay 2018).
- AKT, RKT, DKT (Piech), Khajah's dkt.
- kidlearn_lib (Clement 2015).
- nqg, AdaptiveQG, acl2021-education, rltutor.
- ADM (Liu 2024).
- Orbit.

## Datasets spotted (not downloaded; for `corpus/data/`)

| Dataset | Used by | Public? | Where |
|---|---|---|---|
| Duolingo HLR, 13M traces | Settles 2016, MEMORIZE, DRL-SRS, Jeong 2026 | Yes | Harvard Dataverse doi:10.7910/DVN/N8XJME |
| Duolingo SLAM 2018 | Settles 2018, Rich 2018, LM-KT, Cui 2023, Ruan 2021 | Yes | Harvard Dataverse doi:10.7910/DVN/8SWHNO |
| KARL trivia study logs **with card text** | Shu 2024 | Yes | huggingface.co/datasets/nbalepur/KARL (also in the repo's `data/`) |
| anki-revlogs-10k | Schill 2026, Kannan 2026, srs-benchmark | Yes | Hugging Face open-spaced-repetition (FSRS agent) |
| slepemapy.cz geography practice | Pelánek 2017, Nagatani 2019 | Yes | fi.muni.cz/adaptivelearning/?a=data |
| ASSISTments 2009/12/15/17, KDD Cup 2010 Algebra/Bridge, Statics | DAS3H, AKT, Gervet, pyKT, PSI-KT, HawkesKT | Yes | Various; pyKT documents them |
| EdNet KT1–4 | SAINT/SAINT+ | Yes | github.com/riiid/ednet |
| Junyi 2015 | PSI-KT, Liu 2026 | Yes | |
| XES3G5M (question text and concept tree) | Liu 2023 | Licensed | github.com/ai4ed/XES3G5M |
| OULAD | Guerra 2026 | Yes | |
| srs-prompts (graded LLM flashcards) | Kirkby & Matuschak 2026 | Yes | huggingface.co/datasets/laddermedia/srs-prompts |
| Mnemosyne logs and MTurk Japanese vocabulary | Reddy 2016 | Unverified | siddharth.io/leitnerq |
| Swift driving-theory app | Upadhyay 2020 | Partial (stats CSV in repo) | spaced-selection repo |
| Human memory reference data | Wang 2026 | Yes (per paper) | simulating-memory repo |
| Not public | | No | Lindsey 2014 middle-school Spanish (DASH); Zaidi 2020 Cambridge vocabulary; MemoryLab/SlimStampen ~100M trials (van der Velde 2024); Math Garden; ALEKS; Lumosity; Eedi |

## Summary of leads (no local copy)

Pavlik & Anderson 2005; Raaijmakers 2003; Raaijmakers & Shiffrin 1981; Staddon 2002; Walsh 2018 (×2, PPE); Lindsey 2014 thesis*; TADS 2020*; Rafferty 2016; Whitehill & Movellan 2018; Doroudi 2019; Corbett & Anderson 1994; Nagatani 2019*; HawkesKT 2021; Vermeiren 2025*; Sense 2016; Sense & van Rijn 2022*; Wilschut 2023*; Sense 2021 TopiCS*; ROKAN*; SPsyINN*; Ruan 2021*; Zylich 2021; Ma 2023*; Sha 2025; Matayoshi 2019; MoMENt; Zhao 2026; Pokrywka 2023; Cao 2025*; Guerra 2026*; Zhang/Brun/Boyer 2022; Sinha 2019*; Zhao 2025 PRICAI; Jeong 2026*; Wang 2026 ICAIE; Liu 2025 JML; Kurdi 2020.

\* A free copy exists (author page, PMC, preprint server or open-access publisher) but automated fetch was blocked or the host was unreachable. These can be fetched by hand in a browser.

