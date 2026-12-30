-- IEEE 1076-2008 14.7.5.3. Only the selected input event wakes its
-- process. A timed write to the same vector needs no new input event.
entity sparse_parts is end;
architecture rtl of sparse_parts is
  signal src : bit_vector(0 to 33);
  signal q : bit_vector(0 to 34);
begin
  lanes : for i in 0 to 33 generate
    process(src(i)) begin
      q(i) <= src(i);
    end process;
  end generate;
  q(34) <= '1' after 3 ns;
  process begin
    wait for 1 ns;
    src(33) <= '1';
    wait for 0 ns;
    wait for 0 ns;
    assert q(33) = '1' and q(33)'active and not q(0)'active severity failure;
    wait for 1 ns;
    src(0) <= '1'; src(16) <= '1'; src(33) <= '0';
    wait for 0 ns;
    wait for 0 ns;
    assert q(0) = '1' and q(16) = '1' and q(33) = '0' severity failure;
    wait for 1 ns;
    assert q(34) = '1' and q(34)'event and not q(0)'active severity failure;
    wait for 1 ns;
    assert not q'active severity failure;
    report "PASS sparse parts";
    wait;
  end process;
end;
