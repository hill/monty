# %% [markdown] introduction
# # Interactive uncertainty
#
# Move the confidence slider in `monty notebook examples/interactive.monty`.
# The dependent probability updates without callbacks or hidden notebook state.

# %% controls
let cutoff = slider(0, 1, value: 0.5, step: 0.05, label: "Cutoff")
cutoff
# %% distribution
let measurements = gauss(0.6, cutoff)
hist(measurements)
# %% probability
let above_cutoff = prob(measurements > cutoff)
above_cutoff
