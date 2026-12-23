from early import quiet_after


def test_middle_values_continue_a_pause_but_do_not_start_one():
    assert quiet_after(0.4, 0) == 0
    assert quiet_after(0.3, 0) == 1
    assert quiet_after(0.4, 3) == 4
    assert quiet_after(0.5, 3) == 0
