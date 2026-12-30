-- IEEE 1076-2008 14.7.5. Consecutive updates must clear the preceding
-- delta's attributes even on a quiet group. Equal writes remain active.
entity delta_groups is end;
architecture rtl of delta_groups is
  signal src, late : bit;
begin
  stages : for i in 0 to 39 generate
    signal a, b, c : bit;
  begin
    a <= src;
    b <= a;
    c <= b;
    process
    begin
      wait for 1 ns;
      wait for 0 ns;
      assert src'event and not a'event severity failure;
      wait for 0 ns;
      assert a'event and a'active and a'last_value = '0' and not b'event severity failure;
      wait for 0 ns;
      assert b'event and not a'event and not a'active and not c'event severity failure;
      wait for 0 ns;
      assert c'event and c = '1' and not b'event severity failure;
      wait for 1 ns;
      assert not c'event and not c'active and c'last_event = 1 ns severity failure;
      wait;
    end process;
  end generate;
  process
  begin
    wait for 1 ns;
    src <= '1';
    late <= '1' after 2 ns;
    wait for 1 ns;
    src <= '0'; src <= '1';
    wait for 0 ns;
    assert src'active and not src'event severity failure;
    wait until late = '1';
    assert now = 3 ns and not src'active severity failure;
    report "PASS delta groups";
    wait;
  end process;
end;
