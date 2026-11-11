"""Predictors that know nothing about memory, as the bar a memory model has to clear."""

import math

import numpy as np

# srs-benchmark's MOVING-AVG (model_processors.py): a single running logit, started at 1.2 and moved by a gradient step of 0.3 after each outcome.
MOVING_AVERAGE_START = 1.2
MOVING_AVERAGE_STEP = 0.3


def constant_prediction(y_train: np.ndarray) -> float:
    """The training-set recall rate."""
    return float(np.asarray(y_train, dtype=np.float64).mean())


def moving_average(y: np.ndarray, updates: np.ndarray) -> np.ndarray:
    """Predict each outcome in time order from a running average of earlier ones.

    Every element gets a prediction made before its outcome is used. The running state then moves toward the outcome only where `updates` is true, which lets the average be driven by a subset of the stream.
    """
    y = np.asarray(y)
    updates = np.asarray(updates, dtype=bool)
    x = MOVING_AVERAGE_START
    predictions = np.empty(len(y), dtype=np.float64)
    for index in range(len(y)):
        predictions[index] = 1 / (math.exp(-x) + 1)
        if not updates[index]:
            continue
        if y[index] == 1:
            x += MOVING_AVERAGE_STEP / (math.exp(x) + 1)
        else:
            x -= MOVING_AVERAGE_STEP * math.exp(x) / (math.exp(x) + 1)
    return predictions
