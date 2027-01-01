# Independent handoff exercise

This exercise is prepared for a teammate who has not worked on the implementation. It requires only synthetic data and a candidate package. It has not been run by an external participant as part of local qualification.

1. Follow the standalone [consumer instructions](../consumer/README.md) from an independent directory. Explain the three named tape fields, units, threshold and rounding rule in your own words.
2. Run both the corrected and faulty synthetic CI fixtures locally with the bounded suite runner. Use redacted export first and check that the source and tape are absent. Then explicitly export the full synthetic failure recipe.
3. Give only the synthetic recipe and candidate version to a reviewer. Ask them to reopen the file in the browser and editor, identify the first faulty decision, source line and completed step, and compare the observed value to the independently documented expectation.
4. Change the faulty `>` to `>=`, run the corrected suite, and explain the result. Repeat with one novel synthetic order at an equality or rounding boundary that you choose independently.
5. Record elapsed time to first successful run and to diagnosis, whether source/tape export was clear, any blocker, the exact verified stop, and one accessibility or installation issue. Keep real business inputs and machine identifiers out of shared artifacts.

Acceptance requires the external participant to install or consume the candidate independently, reproduce a verified failure and correction, and provide their own observations. Local authored sample tests do not establish adoption or an independent review.
